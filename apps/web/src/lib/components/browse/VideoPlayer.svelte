<script lang="ts">
  import Check from 'lucide-svelte/icons/check';
  import ChevronLeft from 'lucide-svelte/icons/chevron-left';
  import Copy from 'lucide-svelte/icons/copy';
  import LoaderCircle from 'lucide-svelte/icons/loader-circle';
  import Maximize from 'lucide-svelte/icons/maximize';
  import Minimize from 'lucide-svelte/icons/minimize';
  import Pause from 'lucide-svelte/icons/pause';
  import Play from 'lucide-svelte/icons/play';
  import RotateCcw from 'lucide-svelte/icons/rotate-ccw';
  import Sun from 'lucide-svelte/icons/sun';
  import VideoOff from 'lucide-svelte/icons/video-off';
  import Volume1 from 'lucide-svelte/icons/volume-1';
  import Volume2 from 'lucide-svelte/icons/volume-2';
  import VolumeX from 'lucide-svelte/icons/volume-x';
  import ZoomIn from 'lucide-svelte/icons/zoom-in';
  import { copyText } from '$lib/actions';
  import { mediaStreamUrl } from '$lib/api';
  import { connection } from '$lib/stores/connection.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import { lockScrollBleed } from '$lib/utils/keyboard';
  import { imageUrl } from '$lib/utils/links';
  import {
    VIDEO_GESTURE,
    clamp,
    clampPanOffset,
    clampScale,
    classifyVerticalSide,
    computeBrightnessScrimOpacity,
    computePanBounds,
    computeSeekTarget,
    computeVerticalControlValue,
    detectGestureAxis,
    distanceBetweenPoints,
    formatDurationBadge,
    formatMediaTime,
    formatPlaybackSpeed,
    formatSignedSeconds,
    midpointBetweenPoints,
    type GestureAxis,
    type Point2D,
  } from '$lib/utils/media-gestures';

  let {
    url,
    coverUrl = '',
    duration = null,
    width = null,
    height = null,
  }: {
    url: string;
    coverUrl?: string;
    duration?: number | null;
    width?: number | null;
    height?: number | null;
  } = $props();

  const MAX_HEIGHT = 380;

  // Persist user-adjusted brightness within the session across video players.
  let sessionBrightness = 1.0;

  function normalizeMediaUrl(raw: string): string {
    const trimmed = raw.trim();
    if (!trimmed) return '';
    if (trimmed.startsWith('//')) return `https:${trimmed}`;
    return trimmed;
  }

  const resolvedUrl = $derived(normalizeMediaUrl(url));
  const resolvedCover = $derived(coverUrl ? imageUrl(coverUrl) : '');
  const durationBadgeText = $derived(formatDurationBadge(duration));
  const proxyUrl = $derived(resolvedUrl ? mediaStreamUrl(resolvedUrl, connection.baseUrl) : '');

  const hasDims = $derived(
    width !== null && height !== null && Number.isFinite(width) && Number.isFinite(height) && width > 0 && height > 0,
  );
  const aspectRatio = $derived.by(() => {
    if (!hasDims) return 16 / 9;
    return Math.min(2.4, Math.max(0.5, width! / height!));
  });
  const containerMaxWidth = $derived(
    hasDims ? (aspectRatio < 1 ? Math.round(MAX_HEIGHT * aspectRatio) : 640) : 540,
  );

  let playerState = $state<{
    url: string;
    playing: boolean;
    stage: 'proxy' | 'direct' | 'failed';
    coverFailed: boolean;
  }>({
    url: '',
    playing: false,
    stage: 'proxy',
    coverFailed: false,
  });

  const current = $derived(
    playerState.url === resolvedUrl
      ? playerState
      : { url: resolvedUrl, playing: false, stage: 'proxy' as const, coverFailed: false },
  );

  const activeSrc = $derived(current.stage === 'proxy' ? proxyUrl : resolvedUrl);
  const showCover = $derived(Boolean(resolvedCover) && !current.coverFailed);

  let stageEl = $state<HTMLDivElement | null>(null);
  let videoEl = $state<HTMLVideoElement | null>(null);

  // Playback state
  let paused = $state(true);
  let ended = $state(false);
  let buffering = $state(false);
  let currentTime = $state(0);
  let mediaDuration = $state(0);
  let bufferedEnd = $state(0);
  let volume = $state(1);
  let muted = $state(false);
  let brightness = $state(sessionBrightness);
  let playbackRate = $state(1.0);
  let speedMenuOpen = $state(false);
  let controlsVisible = $state(true);

  // Fullscreen state
  let nativeFullscreen = $state(false);
  let cssFullscreen = $state(false);
  let releaseFullscreenLayer: (() => void) | null = null;
  const isFullscreen = $derived(nativeFullscreen || cssFullscreen);

  // Zoom / Pan state
  let zoomScale = $state(1.0);
  let panOffset = $state<Point2D>({ x: 0, y: 0 });
  let zoomResetting = $state(false);
  const isZoomed = $derived(zoomScale > VIDEO_GESTURE.ZOOM_ACTIVE_THRESHOLD);

  // Gesture HUD states
  type ActiveHud =
    | { kind: 'seek'; targetTime: number; deltaSeconds: number; progress: number }
    | { kind: 'volume'; value: number }
    | { kind: 'brightness'; value: number }
    | { kind: 'zoom'; scale: number };

  let activeHud = $state<ActiveHud | null>(null);
  let longPressActive = $state(false);
  let savedPlaybackRate = 1.0;
  let tapBadge = $state<{ icon: 'play' | 'pause'; seq: number } | null>(null);

  // Progress bar scrubbing state
  let barScrubbing = $state(false);
  let barScrubTime = $state(0);
  let barScrubRatio = $state(0);

  // Derived display values
  const effectiveDuration = $derived(
    Number.isFinite(mediaDuration) && mediaDuration > 0
      ? mediaDuration
      : duration !== null && Number.isFinite(duration) && duration > 0
        ? duration
        : 0,
  );
  const displayTime = $derived(
    barScrubbing
      ? barScrubTime
      : activeHud?.kind === 'seek'
        ? activeHud.targetTime
        : currentTime,
  );
  const playedRatio = $derived(
    effectiveDuration > 0 ? clamp(displayTime / effectiveDuration, 0, 1) : 0,
  );
  const bufferedRatio = $derived(
    effectiveDuration > 0 ? clamp(bufferedEnd / effectiveDuration, 0, 1) : 0,
  );
  const brightnessScrimOpacity = $derived(computeBrightnessScrimOpacity(brightness));
  const effectiveVolume = $derived(muted ? 0 : volume);

  let copied = $state(false);
  let copyTimer: ReturnType<typeof setTimeout> | null = null;
  let hideControlsTimer: ReturnType<typeof setTimeout> | null = null;
  let longPressTimer: ReturnType<typeof setTimeout> | null = null;
  let singleTapTimer: ReturnType<typeof setTimeout> | null = null;
  let tapBadgeTimer: ReturnType<typeof setTimeout> | null = null;
  let zoomResetTimer: ReturnType<typeof setTimeout> | null = null;

  // Touch gesture tracking
  let lastTouchAt = 0;
  let lastTap = { time: 0, x: 0, y: 0 };
  let touchState = {
    active: false,
    startX: 0,
    startY: 0,
    lastX: 0,
    lastY: 0,
    axis: 'none' as GestureAxis,
    side: 'right' as 'left' | 'right',
    startTime: 0,
    startVolume: 1,
    startBrightness: 1,
    moved: false,
    hadMultiTouch: false,
    longPressed: false,
    pinchStartDist: 0,
    pinchStartScale: 1,
    pinchLastMid: { x: 0, y: 0 } as Point2D,
  };

  function clearTimer(timer: ReturnType<typeof setTimeout> | null) {
    if (timer) clearTimeout(timer);
    return null;
  }

  function scheduleHideControls() {
    hideControlsTimer = clearTimer(hideControlsTimer);
    if (paused || ended || speedMenuOpen || barScrubbing) return;
    hideControlsTimer = setTimeout(() => {
      if (!paused && !ended && !speedMenuOpen && !barScrubbing) {
        controlsVisible = false;
      }
      hideControlsTimer = null;
    }, VIDEO_GESTURE.CONTROLS_AUTO_HIDE_MS);
  }

  function showControls() {
    controlsVisible = true;
    scheduleHideControls();
  }

  function toggleControls() {
    if (controlsVisible && !paused && !ended) {
      speedMenuOpen = false;
      hideControlsTimer = clearTimer(hideControlsTimer);
      controlsVisible = false;
    } else {
      showControls();
    }
  }

  function triggerTapBadge(icon: 'play' | 'pause') {
    const seq = (tapBadge?.seq ?? 0) + 1;
    tapBadge = { icon, seq };
    tapBadgeTimer = clearTimer(tapBadgeTimer);
    tapBadgeTimer = setTimeout(() => {
      if (tapBadge?.seq === seq) tapBadge = null;
      tapBadgeTimer = null;
    }, 560);
  }

  function togglePlayPause(withBadge = false) {
    const v = videoEl;
    if (!v) return;
    if (v.paused || v.ended) {
      if (v.ended) v.currentTime = 0;
      void v.play().catch(() => {});
      if (withBadge) triggerTapBadge('play');
      scheduleHideControls();
    } else {
      v.pause();
      if (withBadge) triggerTapBadge('pause');
      controlsVisible = true;
      hideControlsTimer = clearTimer(hideControlsTimer);
    }
  }

  function setSpeed(rate: number) {
    const v = videoEl;
    playbackRate = rate;
    savedPlaybackRate = rate;
    if (v) v.playbackRate = rate;
    speedMenuOpen = false;
    scheduleHideControls();
  }

  function toggleMute() {
    const v = videoEl;
    if (!v) return;
    if (v.muted || v.volume === 0) {
      v.muted = false;
      if (v.volume === 0) v.volume = 0.6;
    } else {
      v.muted = true;
    }
    muted = v.muted;
    volume = v.volume;
    scheduleHideControls();
  }

  function setVolumeLevel(next: number) {
    const v = videoEl;
    const clamped = clamp(next, 0, 1);
    volume = clamped;
    muted = clamped === 0;
    if (v) {
      v.volume = clamped;
      v.muted = clamped === 0;
    }
  }

  function resetZoom(animate = true) {
    if (animate) {
      zoomResetting = true;
      zoomResetTimer = clearTimer(zoomResetTimer);
      zoomResetTimer = setTimeout(() => {
        zoomResetting = false;
        zoomResetTimer = null;
      }, 220);
    }
    zoomScale = 1.0;
    panOffset = { x: 0, y: 0 };
  }

  function clampVideoPan(next: Point2D, s = zoomScale): Point2D {
    const rect = stageEl?.getBoundingClientRect();
    const w = rect?.width || 1;
    const h = rect?.height || 1;
    const bounds = computePanBounds(w, h, w, h, s);
    return clampPanOffset(next, bounds);
  }

  function exitCssFullscreen() {
    cssFullscreen = false;
    if (releaseFullscreenLayer) {
      const release = releaseFullscreenLayer;
      releaseFullscreenLayer = null;
      release();
    }
  }

  async function toggleFullscreen() {
    const el = stageEl;
    if (!el) return;

    if (nativeFullscreen) {
      try {
        await document.exitFullscreen();
      } catch {
        nativeFullscreen = false;
      }
      return;
    }

    if (cssFullscreen) {
      exitCssFullscreen();
      return;
    }

    if (typeof el.requestFullscreen === 'function') {
      try {
        await el.requestFullscreen();
        showControls();
        return;
      } catch {
        // Fall through to CSS fixed fullscreen overlay for Android WebView / iOS Safari
      }
    }

    cssFullscreen = true;
    releaseFullscreenLayer = ui.pushLayer('video-fullscreen', exitCssFullscreen);
    showControls();
  }

  $effect(() => {
    const onFsChange = () => {
      nativeFullscreen = Boolean(stageEl && document.fullscreenElement === stageEl);
      if (nativeFullscreen && cssFullscreen) {
        exitCssFullscreen();
      }
    };
    document.addEventListener('fullscreenchange', onFsChange);
    return () => {
      document.removeEventListener('fullscreenchange', onFsChange);
    };
  });

  $effect(() => {
    return () => {
      copyTimer = clearTimer(copyTimer);
      hideControlsTimer = clearTimer(hideControlsTimer);
      longPressTimer = clearTimer(longPressTimer);
      singleTapTimer = clearTimer(singleTapTimer);
      tapBadgeTimer = clearTimer(tapBadgeTimer);
      zoomResetTimer = clearTimer(zoomResetTimer);
      if (releaseFullscreenLayer) {
        releaseFullscreenLayer();
        releaseFullscreenLayer = null;
      }
    };
  });

  function patchState(patch: Partial<Omit<typeof playerState, 'url'>>) {
    playerState = { ...current, url: resolvedUrl, ...patch };
  }

  function startPlayback(e: MouseEvent) {
    e.stopPropagation();
    if (!resolvedUrl) {
      patchState({ playing: true, stage: 'failed' });
      return;
    }
    paused = false;
    ended = false;
    buffering = true;
    controlsVisible = true;
    resetZoom(false);
    patchState({ playing: true, stage: 'proxy' });
  }

  function handleVideoError() {
    buffering = false;
    if (current.stage === 'proxy' && proxyUrl !== resolvedUrl) {
      buffering = true;
      patchState({ stage: 'direct' });
    } else {
      if (cssFullscreen) exitCssFullscreen();
      patchState({ stage: 'failed' });
    }
  }

  function retryPlayback(e: MouseEvent) {
    e.stopPropagation();
    if (!resolvedUrl) return;
    buffering = true;
    ended = false;
    currentTime = 0;
    resetZoom(false);
    patchState({ playing: true, stage: 'proxy' });
  }

  async function copyVideoLink(e: MouseEvent) {
    e.stopPropagation();
    if (!resolvedUrl) return;
    await copyText(resolvedUrl, '已复制视频链接');
    copied = true;
    copyTimer = clearTimer(copyTimer);
    copyTimer = setTimeout(() => (copied = false), 1800);
  }

  function updateBuffered(v: HTMLVideoElement) {
    if (v.buffered.length > 0) {
      let maxEnd = 0;
      for (let i = 0; i < v.buffered.length; i++) {
        const end = v.buffered.end(i);
        if (end > maxEnd) maxEnd = end;
      }
      bufferedEnd = maxEnd;
    }
  }

  function endLongPress() {
    longPressTimer = clearTimer(longPressTimer);
    if (!longPressActive) return;
    longPressActive = false;
    const v = videoEl;
    if (v) v.playbackRate = savedPlaybackRate;
    playbackRate = savedPlaybackRate;
  }

  function bindGestureSurface(node: HTMLElement): () => void {
    const onTouchStart = (e: TouchEvent) => {
      if (!videoEl || !stageEl) return;
      lastTouchAt = performance.now();
      speedMenuOpen = false;

      if (e.touches.length === 2) {
        // Two-finger pinch cancels single-finger long-press & seek/volume/brightness
        e.preventDefault();
        longPressTimer = clearTimer(longPressTimer);
        if (longPressActive) endLongPress();
        if (activeHud && activeHud.kind !== 'zoom') activeHud = null;

        const a = { x: e.touches[0]!.clientX, y: e.touches[0]!.clientY };
        const b = { x: e.touches[1]!.clientX, y: e.touches[1]!.clientY };
        touchState = {
          ...touchState,
          active: true,
          moved: true,
          axis: 'none',
          hadMultiTouch: true,
          longPressed: false,
          pinchStartDist: Math.max(1, distanceBetweenPoints(a, b)),
          pinchStartScale: zoomScale,
          pinchLastMid: midpointBetweenPoints(a, b),
        };
        activeHud = { kind: 'zoom', scale: zoomScale };
        return;
      }

      if (e.touches.length !== 1) return;
      const t = e.touches[0]!;
      const rect = stageEl.getBoundingClientRect();
      touchState = {
        active: true,
        startX: t.clientX,
        startY: t.clientY,
        lastX: t.clientX,
        lastY: t.clientY,
        axis: 'none',
        side: classifyVerticalSide(t.clientX, rect.left, rect.width),
        startTime: videoEl.currentTime || 0,
        startVolume: videoEl.muted ? 0 : videoEl.volume,
        startBrightness: brightness,
        moved: false,
        hadMultiTouch: false,
        longPressed: false,
        pinchStartDist: 0,
        pinchStartScale: zoomScale,
        pinchLastMid: { x: t.clientX, y: t.clientY },
      };

      // Arm long-press 2.0x speed while playing and not zoomed
      longPressTimer = clearTimer(longPressTimer);
      if (!videoEl.paused && !videoEl.ended && !isZoomed) {
        longPressTimer = setTimeout(() => {
          longPressTimer = null;
          if (!touchState.active || touchState.moved || touchState.hadMultiTouch) return;
          if (!videoEl || videoEl.paused || videoEl.ended) return;
          touchState.longPressed = true;
          savedPlaybackRate = videoEl.playbackRate || playbackRate || 1.0;
          videoEl.playbackRate = VIDEO_GESTURE.LONG_PRESS_SPEED;
          playbackRate = VIDEO_GESTURE.LONG_PRESS_SPEED;
          longPressActive = true;
        }, VIDEO_GESTURE.LONG_PRESS_MS);
      }
    };

    const onTouchMove = (e: TouchEvent) => {
      if (!touchState.active || !videoEl || !stageEl) return;
      // Always preventDefault on active gesture surface so thread never scrolls / refreshes
      e.preventDefault();
      lastTouchAt = performance.now();

      if (e.touches.length >= 2) {
        const a = { x: e.touches[0]!.clientX, y: e.touches[0]!.clientY };
        const b = { x: e.touches[1]!.clientX, y: e.touches[1]!.clientY };
        const dist = Math.max(1, distanceBetweenPoints(a, b));
        const mid = midpointBetweenPoints(a, b);
        const nextScale = clampScale(
          (touchState.pinchStartScale * dist) / Math.max(1, touchState.pinchStartDist),
          VIDEO_GESTURE.MIN_SCALE,
          VIDEO_GESTURE.MAX_SCALE,
        );
        const midDx = mid.x - touchState.pinchLastMid.x;
        const midDy = mid.y - touchState.pinchLastMid.y;
        touchState.pinchLastMid = mid;
        zoomScale = nextScale;
        panOffset = nextScale <= VIDEO_GESTURE.ZOOM_ACTIVE_THRESHOLD
          ? { x: 0, y: 0 }
          : clampVideoPan({ x: panOffset.x + midDx, y: panOffset.y + midDy }, nextScale);
        activeHud = { kind: 'zoom', scale: nextScale };
        return;
      }

      if (touchState.hadMultiTouch || touchState.longPressed) return;
      const t = e.touches[0]!;
      const dx = t.clientX - touchState.startX;
      const dy = t.clientY - touchState.startY;
      const stepX = t.clientX - touchState.lastX;
      const stepY = t.clientY - touchState.lastY;
      touchState.lastX = t.clientX;
      touchState.lastY = t.clientY;

      if (touchState.axis === 'none') {
        const axis = detectGestureAxis(dx, dy, VIDEO_GESTURE.AXIS_LOCK_PX);
        if (axis !== 'none') {
          touchState.axis = axis;
          touchState.moved = true;
          longPressTimer = clearTimer(longPressTimer);
        } else {
          return;
        }
      }

      // When zoomed in, single-finger drag pans within clamped bounds
      if (isZoomed) {
        panOffset = clampVideoPan({ x: panOffset.x + stepX, y: panOffset.y + stepY });
        return;
      }

      const rect = stageEl.getBoundingClientRect();
      if (touchState.axis === 'horizontal') {
        const seek = computeSeekTarget(touchState.startTime, dx, rect.width, effectiveDuration);
        activeHud = {
          kind: 'seek',
          targetTime: seek.targetTime,
          deltaSeconds: seek.deltaSeconds,
          progress: seek.progress,
        };
      } else if (touchState.side === 'right') {
        const nextVol = computeVerticalControlValue(
          touchState.startVolume,
          dy,
          rect.height,
          0,
          1,
        );
        setVolumeLevel(nextVol);
        activeHud = { kind: 'volume', value: nextVol };
      } else {
        const nextBrightness = computeVerticalControlValue(
          touchState.startBrightness,
          dy,
          rect.height,
          VIDEO_GESTURE.MIN_BRIGHTNESS,
          VIDEO_GESTURE.MAX_BRIGHTNESS,
        );
        brightness = nextBrightness;
        sessionBrightness = nextBrightness;
        activeHud = { kind: 'brightness', value: nextBrightness };
      }
    };

    const onTouchEnd = (e: TouchEvent) => {
      if (!touchState.active) return;
      lastTouchAt = performance.now();

      if (e.touches.length > 0) {
        // One finger lifted from a 2-finger pinch: keep scale cleanly, wait until all lift
        const remaining = e.touches[0]!;
        touchState.lastX = remaining.clientX;
        touchState.lastY = remaining.clientY;
        return;
      }

      const wasLongPressed = touchState.longPressed;
      const wasMultiTouch = touchState.hadMultiTouch;
      const wasMoved = touchState.moved;
      const endHud = activeHud;
      const endX = touchState.lastX;
      const endY = touchState.lastY;

      longPressTimer = clearTimer(longPressTimer);
      touchState.active = false;
      touchState.hadMultiTouch = false;
      touchState.longPressed = false;
      touchState.axis = 'none';
      activeHud = null;

      if (wasLongPressed) {
        endLongPress();
        scheduleHideControls();
        return;
      }

      if (wasMultiTouch) {
        if (zoomScale < 1.05) resetZoom(true);
        scheduleHideControls();
        return;
      }

      if (endHud?.kind === 'seek' && videoEl && effectiveDuration > 0) {
        videoEl.currentTime = endHud.targetTime;
        currentTime = endHud.targetTime;
        ended = false;
        scheduleHideControls();
        return;
      }

      if (wasMoved) {
        scheduleHideControls();
        return;
      }

      // Single-tap / double-tap detection
      const now = performance.now();
      const dt = now - lastTap.time;
      const dist = Math.hypot(endX - lastTap.x, endY - lastTap.y);
      if (dt > 0 && dt < VIDEO_GESTURE.DOUBLE_TAP_MS && dist < VIDEO_GESTURE.DOUBLE_TAP_DIST_PX) {
        singleTapTimer = clearTimer(singleTapTimer);
        lastTap = { time: 0, x: 0, y: 0 };
        togglePlayPause(true);
        return;
      }

      lastTap = { time: now, x: endX, y: endY };
      singleTapTimer = clearTimer(singleTapTimer);
      singleTapTimer = setTimeout(() => {
        singleTapTimer = null;
        toggleControls();
      }, VIDEO_GESTURE.DOUBLE_TAP_MS);
    };

    const onTouchCancel = () => {
      longPressTimer = clearTimer(longPressTimer);
      endLongPress();
      touchState.active = false;
      touchState.hadMultiTouch = false;
      touchState.longPressed = false;
      touchState.axis = 'none';
      activeHud = null;
      if (zoomScale < 1.05) resetZoom(true);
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
    };
  }

  function handleSurfaceClick() {
    if (performance.now() - lastTouchAt < 450) return;
    if (speedMenuOpen) {
      speedMenuOpen = false;
      return;
    }
    toggleControls();
  }

  function handleSurfaceDblClick() {
    if (performance.now() - lastTouchAt < 450) return;
    togglePlayPause(true);
  }

  // Interactive progress bar scrubbing (works for both mouse and touch)
  function ratioFromBarEvent(e: PointerEvent): number {
    const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
    return clamp((e.clientX - rect.left) / Math.max(1, rect.width), 0, 1);
  }

  function onBarDown(e: PointerEvent) {
    e.stopPropagation();
    if (effectiveDuration <= 0) return;
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    barScrubbing = true;
    hideControlsTimer = clearTimer(hideControlsTimer);
    barScrubRatio = ratioFromBarEvent(e);
    barScrubTime = barScrubRatio * effectiveDuration;
  }

  function onBarMove(e: PointerEvent) {
    if (!barScrubbing || effectiveDuration <= 0) return;
    e.stopPropagation();
    barScrubRatio = ratioFromBarEvent(e);
    barScrubTime = barScrubRatio * effectiveDuration;
  }

  function onBarUp(e: PointerEvent) {
    if (!barScrubbing) return;
    e.stopPropagation();
    const ratio = ratioFromBarEvent(e);
    barScrubbing = false;
    if (videoEl && effectiveDuration > 0) {
      const target = ratio * effectiveDuration;
      videoEl.currentTime = target;
      currentTime = target;
      ended = false;
    }
    scheduleHideControls();
  }

  function onBarCancel() {
    barScrubbing = false;
    scheduleHideControls();
  }

  const VolumeIcon = $derived(
    effectiveVolume === 0 ? VolumeX : effectiveVolume < 0.5 ? Volume1 : Volume2,
  );
  const HudVolumeIcon = $derived(
    activeHud?.kind === 'volume'
      ? activeHud.value === 0
        ? VolumeX
        : activeHud.value < 0.5
          ? Volume1
          : Volume2
      : VolumeIcon,
  );
</script>

<!-- Outer placeholder preserves inline layout slot when CSS fallback fullscreen is active -->
<div
  role="presentation"
  class="mt-2 w-full max-w-full"
  style:max-width="{containerMaxWidth}px"
  style:aspect-ratio={String(aspectRatio)}
  style:max-height="{MAX_HEIGHT}px"
  onclick={(e) => e.stopPropagation()}
  onkeydown={(e) => e.stopPropagation()}
>
  <div
    bind:this={stageEl}
    class={isFullscreen
      ? cssFullscreen
        ? 'fixed inset-0 z-[90] flex h-dvh w-screen items-center justify-center overflow-hidden bg-black text-white select-none'
        : 'relative flex size-full items-center justify-center overflow-hidden bg-black text-white select-none'
      : 'relative size-full overflow-hidden rounded-xl border border-line/60 bg-sunken shadow-sm dark:border-line'}
    {@attach isFullscreen ? lockScrollBleed : undefined}
  >
    {#if !current.playing}
      <button
        type="button"
        class="group relative flex size-full items-center justify-center overflow-hidden bg-gradient-to-br from-[#262c38] via-[#1c212b] to-[#12161d] text-white focus-visible:outline-offset-[-2px]"
        aria-label={durationBadgeText ? `播放视频，时长 ${durationBadgeText}` : '播放视频'}
        onclick={startPlayback}
      >
        {#if showCover}
          <img
            src={resolvedCover}
            alt="视频封面"
            loading="lazy"
            decoding="async"
            draggable="false"
            referrerpolicy="no-referrer"
            class="absolute inset-0 size-full object-cover transition-transform duration-300 group-hover:scale-[1.02]"
            onerror={() => patchState({ coverFailed: true })}
          />
          <span
            class="pointer-events-none absolute inset-0 bg-gradient-to-t from-black/50 via-black/15 to-black/10"
            aria-hidden="true"
          ></span>
        {:else}
          <span
            class="pointer-events-none absolute inset-0 bg-[radial-gradient(circle_at_50%_38%,rgba(255,255,255,0.08),transparent_65%)]"
            aria-hidden="true"
          ></span>
        {/if}

        <span class="pointer-events-none absolute inset-0 flex items-center justify-center" aria-hidden="true">
          <span
            class="flex size-14 items-center justify-center rounded-full bg-black/45 text-white shadow-lg ring-1 ring-white/25 backdrop-blur-md transition-transform duration-200 group-hover:scale-105 group-active:scale-95"
          >
            <Play size={26} fill="currentColor" class="ml-0.5" />
          </span>
        </span>

        {#if durationBadgeText}
          <span
            class="absolute right-2.5 bottom-2.5 rounded-md bg-black/60 px-2 py-0.5 text-xs font-medium text-white tabular-nums backdrop-blur-sm"
          >
            {durationBadgeText}
          </span>
        {/if}
      </button>
    {:else if current.stage === 'failed'}
      <div
        class="flex size-full flex-col items-center justify-center gap-3 bg-gradient-to-br from-[#232934] to-[#13171e] px-5 py-6 text-center text-white"
        role="status"
      >
        <div class="flex size-12 items-center justify-center rounded-full bg-white/10 text-white/85">
          <VideoOff size={24} />
        </div>
        <div class="space-y-1">
          <p class="text-sm font-medium text-white">视频暂无法直接播放</p>
          <p class="text-xs text-white/65">可能因网络波动或视频源限制无法加载</p>
        </div>
        <div class="flex flex-wrap items-center justify-center gap-2 pt-1">
          {#if resolvedUrl}
            <button
              type="button"
              class="inline-flex h-8 items-center gap-1.5 rounded-full bg-white/15 px-3.5 text-xs font-medium text-white backdrop-blur-sm transition-colors hover:bg-white/25 active:scale-[0.98]"
              onclick={(e) => void copyVideoLink(e)}
            >
              {#if copied}
                <Check size={13} />
                <span>已复制链接</span>
              {:else}
                <Copy size={13} />
                <span>复制视频链接</span>
              {/if}
            </button>
            <button
              type="button"
              class="inline-flex h-8 items-center gap-1.5 rounded-full border border-white/20 px-3.5 text-xs font-medium text-white/90 transition-colors hover:bg-white/10 active:scale-[0.98]"
              onclick={retryPlayback}
            >
              <RotateCcw size={13} />
              <span>重试</span>
            </button>
          {/if}
        </div>
      </div>
    {:else}
      <!-- Active Bilibili-style gesture player -->
      <div class="relative size-full overflow-hidden bg-black text-white">
        {#key `${current.stage}:${activeSrc}`}
          <!-- 用户点击播放后才挂载，允许带声自动播放 -->
          <!-- svelte-ignore a11y_media_has_caption, a11y_autoplay -->
          <video
            bind:this={videoEl}
            src={activeSrc}
            autoplay
            playsinline
            preload="metadata"
            poster={showCover ? resolvedCover : undefined}
            class="size-full bg-black object-contain will-change-transform"
            style:transform="translate3d({panOffset.x}px, {panOffset.y}px, 0) scale({zoomScale})"
            style:transition={zoomResetting ? 'transform 200ms cubic-bezier(0.22, 1, 0.36, 1)' : 'none'}
            onloadedmetadata={(e) => {
              const v = e.currentTarget as HTMLVideoElement;
              mediaDuration = Number.isFinite(v.duration) ? v.duration : 0;
              volume = v.volume;
              muted = v.muted;
              v.playbackRate = playbackRate;
              updateBuffered(v);
            }}
            ondurationchange={(e) => {
              const v = e.currentTarget as HTMLVideoElement;
              mediaDuration = Number.isFinite(v.duration) ? v.duration : 0;
            }}
            ontimeupdate={(e) => {
              const v = e.currentTarget as HTMLVideoElement;
              if (!barScrubbing) currentTime = v.currentTime;
              updateBuffered(v);
            }}
            onprogress={(e) => updateBuffered(e.currentTarget as HTMLVideoElement)}
            onplay={() => {
              paused = false;
              ended = false;
              scheduleHideControls();
            }}
            onpause={() => {
              paused = true;
              controlsVisible = true;
              hideControlsTimer = clearTimer(hideControlsTimer);
            }}
            onended={() => {
              paused = true;
              ended = true;
              controlsVisible = true;
              buffering = false;
              endLongPress();
              hideControlsTimer = clearTimer(hideControlsTimer);
            }}
            onwaiting={() => (buffering = true)}
            oncanplay={() => (buffering = false)}
            onplaying={() => {
              buffering = false;
              paused = false;
              ended = false;
              scheduleHideControls();
            }}
            onvolumechange={(e) => {
              const v = e.currentTarget as HTMLVideoElement;
              volume = v.volume;
              muted = v.muted;
            }}
            onratechange={(e) => {
              const v = e.currentTarget as HTMLVideoElement;
              if (!longPressActive) playbackRate = v.playbackRate;
            }}
            onerror={handleVideoError}
          ></video>
        {/key}

        <!-- Software brightness scrim (15% - 100%, works identically in WebView & desktop) -->
        <div
          class="pointer-events-none absolute inset-0 bg-black transition-opacity duration-75"
          style:opacity={brightnessScrimOpacity}
          aria-hidden="true"
        ></div>

        <!-- Dedicated non-scrolling gesture surface -->
        <div
          class="absolute inset-0 touch-none overscroll-contain"
          role="presentation"
          {@attach bindGestureSurface}
          onclick={handleSurfaceClick}
          ondblclick={handleSurfaceDblClick}
        ></div>

        <!-- Long-press 2.0x speed top pill -->
        {#if longPressActive}
          <div
            class="pointer-events-none absolute top-[max(12px,env(safe-area-inset-top,0px))] left-1/2 z-20 flex -translate-x-1/2 items-center gap-1.5 rounded-full bg-black/70 px-3 py-1 text-xs font-medium text-white shadow-lg ring-1 ring-white/15 backdrop-blur-md"
            role="status"
          >
            <span class="animate-pulse text-accent">▶▶</span>
            <span>2.0× 倍速播放中</span>
          </div>
        {/if}

        <!-- Zoom reset quick pill when zoomed -->
        {#if isZoomed}
          <button
            type="button"
            class="absolute top-[max(12px,env(safe-area-inset-top,0px))] left-1/2 z-30 inline-flex -translate-x-1/2 items-center gap-1.5 rounded-full bg-black/70 px-3 py-1 text-xs font-medium text-white shadow-lg ring-1 ring-white/20 backdrop-blur-md transition-colors hover:bg-black/85 active:scale-95 {longPressActive ? 'translate-y-8' : ''}"
            onclick={(e) => {
              e.stopPropagation();
              resetZoom(true);
            }}
          >
            <ZoomIn size={13} />
            <span class="tabular-nums">{zoomScale.toFixed(1)}×</span>
            <span class="text-white/75">重置缩放</span>
          </button>
        {/if}

        <!-- Center buffering spinner -->
        {#if buffering && !activeHud && !ended}
          <div class="pointer-events-none absolute inset-0 z-10 flex items-center justify-center">
            <LoaderCircle size={32} class="animate-spin text-white/90 drop-shadow-sm" />
          </div>
        {/if}

        <!-- Center replay button when video ends -->
        {#if ended && !activeHud}
          <button
            type="button"
            class="absolute top-1/2 left-1/2 z-20 flex size-14 -translate-x-1/2 -translate-y-1/2 items-center justify-center rounded-full bg-black/60 text-white shadow-lg ring-1 ring-white/20 backdrop-blur-md transition-transform hover:scale-105 active:scale-95"
            aria-label="重新播放"
            onclick={(e) => {
              e.stopPropagation();
              togglePlayPause(false);
            }}
          >
            <RotateCcw size={24} />
          </button>
        {/if}

        <!-- Double-tap Play/Pause animated feedback badge -->
        {#if tapBadge}
          {#key tapBadge.seq}
            <div
              class="pointer-events-none absolute top-1/2 left-1/2 z-20 flex size-16 -translate-x-1/2 -translate-y-1/2 items-center justify-center rounded-full bg-black/55 text-white shadow-lg backdrop-blur-sm animate-[fade_.55s_ease-out_reverse_forwards]"
              aria-hidden="true"
            >
              {#if tapBadge.icon === 'play'}
                <Play size={28} fill="currentColor" class="ml-0.5" />
              {:else}
                <Pause size={28} fill="currentColor" />
              {/if}
            </div>
          {/key}
        {/if}

        <!-- Live floating center HUD for seek / volume / brightness / zoom gestures -->
        {#if activeHud}
          <div
            class="pointer-events-none absolute top-1/2 left-1/2 z-30 flex min-w-[144px] -translate-x-1/2 -translate-y-1/2 flex-col items-center gap-2 rounded-2xl bg-black/72 px-4 py-3 text-white shadow-xl ring-1 ring-white/15 backdrop-blur-md"
            role="status"
            aria-live="polite"
          >
            {#if activeHud.kind === 'seek'}
              <div class="flex items-baseline gap-1.5 text-sm font-semibold tabular-nums">
                <span>{formatMediaTime(activeHud.targetTime)}</span>
                <span class="text-white/50">/</span>
                <span class="text-white/75">{formatMediaTime(effectiveDuration)}</span>
              </div>
              <span class="text-xs font-medium text-accent tabular-nums">
                {formatSignedSeconds(activeHud.deltaSeconds)}
              </span>
              <div class="h-1 w-full overflow-hidden rounded-full bg-white/25">
                <div
                  class="h-full rounded-full bg-accent"
                  style:width="{(activeHud.progress * 100).toFixed(1)}%"
                ></div>
              </div>
            {:else if activeHud.kind === 'volume'}
              <HudVolumeIcon size={24} class="text-white" />
              <span class="text-xs font-medium tabular-nums">{Math.round(activeHud.value * 100)}%</span>
              <div class="h-1 w-full overflow-hidden rounded-full bg-white/25">
                <div
                  class="h-full rounded-full bg-white"
                  style:width="{(activeHud.value * 100).toFixed(1)}%"
                ></div>
              </div>
            {:else if activeHud.kind === 'brightness'}
              <Sun size={24} class="text-white" />
              <span class="text-xs font-medium tabular-nums">{Math.round(activeHud.value * 100)}%</span>
              <div class="h-1 w-full overflow-hidden rounded-full bg-white/25">
                <div
                  class="h-full rounded-full bg-white"
                  style:width="{(activeHud.value * 100).toFixed(1)}%"
                ></div>
              </div>
            {:else}
              <ZoomIn size={24} class="text-white" />
              <span class="text-sm font-semibold tabular-nums">{activeHud.scale.toFixed(1)}×</span>
            {/if}
          </div>
        {/if}

        <!-- Top bar (shown in fullscreen when controls are visible) -->
        {#if isFullscreen}
          <div
            class="absolute inset-x-0 top-0 z-20 flex items-center justify-between gap-2 bg-gradient-to-b from-black/70 via-black/30 to-transparent pt-[max(12px,env(safe-area-inset-top,0px))] pr-[max(12px,env(safe-area-inset-right,0px))] pb-6 pl-[max(12px,env(safe-area-inset-left,0px))] transition-opacity duration-200 {controlsVisible ? 'opacity-100' : 'pointer-events-none opacity-0'}"
          >
            <button
              type="button"
              class="flex size-10 items-center justify-center rounded-full bg-black/35 text-white backdrop-blur-xs transition-colors hover:bg-white/20"
              aria-label="退出全屏"
              onclick={(e) => {
                e.stopPropagation();
                void toggleFullscreen();
              }}
            >
              <ChevronLeft size={22} />
            </button>

            {#if resolvedUrl}
              <button
                type="button"
                class="inline-flex h-9 items-center gap-1.5 rounded-full bg-black/35 px-3 text-xs font-medium text-white backdrop-blur-xs transition-colors hover:bg-white/20"
                aria-label="复制视频链接"
                onclick={(e) => void copyVideoLink(e)}
              >
                {#if copied}
                  <Check size={14} />
                  <span>已复制</span>
                {:else}
                  <Copy size={14} />
                  <span>复制链接</span>
                {/if}
              </button>
            {/if}
          </div>
        {/if}

        <!-- Bilibili-style bottom controls bar -->
        <div
          class="absolute inset-x-0 bottom-0 z-20 flex flex-col gap-0.5 bg-gradient-to-t from-black/82 via-black/48 to-transparent transition-opacity duration-200 {isFullscreen
            ? 'pt-8 pr-[max(12px,env(safe-area-inset-right,0px))] pb-[max(10px,env(safe-area-inset-bottom,0px))] pl-[max(12px,env(safe-area-inset-left,0px))]'
            : 'px-2.5 pt-6 pb-1.5'} {controlsVisible ? 'opacity-100' : 'pointer-events-none opacity-0'}"
          role="presentation"
          onclick={(e) => e.stopPropagation()}
        >
          <!-- Interactive draggable seek progress bar -->
          <div
            class="group relative flex h-6 cursor-pointer touch-none items-center select-none"
            role="slider"
            tabindex="0"
            aria-label="播放进度"
            aria-valuemin={0}
            aria-valuemax={Math.round(effectiveDuration)}
            aria-valuenow={Math.round(displayTime)}
            onpointerdown={onBarDown}
            onpointermove={onBarMove}
            onpointerup={onBarUp}
            onpointercancel={onBarCancel}
            onkeydown={(e) => {
              if (!videoEl || effectiveDuration <= 0) return;
              if (e.key === 'ArrowRight') {
                e.preventDefault();
                videoEl.currentTime = clamp(videoEl.currentTime + 5, 0, effectiveDuration);
                showControls();
              } else if (e.key === 'ArrowLeft') {
                e.preventDefault();
                videoEl.currentTime = clamp(videoEl.currentTime - 5, 0, effectiveDuration);
                showControls();
              }
            }}
          >
            {#if barScrubbing && effectiveDuration > 0}
              <div
                class="pointer-events-none absolute -top-6 -translate-x-1/2 rounded-md bg-black/80 px-1.5 py-0.5 text-[11px] font-medium text-white tabular-nums shadow-sm"
                style:left="{(barScrubRatio * 100).toFixed(2)}%"
              >
                {formatMediaTime(barScrubTime)}
              </div>
            {/if}
            <div class="relative w-full overflow-hidden rounded-full bg-white/25 transition-all {barScrubbing ? 'h-1.5' : 'h-1 group-hover:h-1.5'}">
              <div
                class="absolute inset-y-0 left-0 bg-white/40"
                style:width="{(bufferedRatio * 100).toFixed(2)}%"
              ></div>
              <div
                class="absolute inset-y-0 left-0 bg-accent"
                style:width="{(playedRatio * 100).toFixed(2)}%"
              ></div>
            </div>
            <span
              class="pointer-events-none absolute size-3 -translate-x-1/2 rounded-full bg-white shadow-sm ring-2 ring-accent/60 transition-transform {barScrubbing ? 'scale-125' : 'scale-100 group-hover:scale-110'}"
              style:left="{(playedRatio * 100).toFixed(2)}%"
              aria-hidden="true"
            ></span>
          </div>

          <!-- Buttons row -->
          <div class="flex h-9 items-center gap-1.5 text-white">
            <button
              type="button"
              class="flex size-9 shrink-0 items-center justify-center rounded-full transition-colors hover:bg-white/15 active:scale-95"
              aria-label={paused || ended ? '播放' : '暂停'}
              onclick={(e) => {
                e.stopPropagation();
                togglePlayPause(false);
              }}
            >
              {#if paused || ended}
                <Play size={18} fill="currentColor" class="ml-0.5" />
              {:else}
                <Pause size={18} fill="currentColor" />
              {/if}
            </button>

            <span class="shrink-0 text-[11px] font-medium tracking-tight text-white/90 tabular-nums">
              {formatMediaTime(displayTime)} / {formatMediaTime(effectiveDuration)}
            </span>

            <div class="min-w-0 flex-1"></div>

            <!-- Speed selector -->
            <div class="relative shrink-0">
              <button
                type="button"
                class="inline-flex h-7 items-center rounded-md px-2 text-xs font-medium text-white/95 tabular-nums transition-colors hover:bg-white/15"
                aria-label="倍速播放"
                aria-expanded={speedMenuOpen}
                onclick={(e) => {
                  e.stopPropagation();
                  speedMenuOpen = !speedMenuOpen;
                  if (speedMenuOpen) {
                    hideControlsTimer = clearTimer(hideControlsTimer);
                  } else {
                    scheduleHideControls();
                  }
                }}
              >
                {playbackRate === 1 ? '倍速' : formatPlaybackSpeed(playbackRate)}
              </button>

              {#if speedMenuOpen}
                <div
                  class="absolute right-0 bottom-9 z-30 flex min-w-[78px] flex-col overflow-hidden rounded-xl border border-white/15 bg-black/88 py-1 shadow-xl backdrop-blur-md"
                  role="menu"
                  aria-label="选择播放倍速"
                >
                  {#each VIDEO_GESTURE.SPEED_OPTIONS as rate (rate)}
                    <button
                      type="button"
                      role="menuitemradio"
                      aria-checked={Math.abs(playbackRate - rate) < 0.01}
                      class="flex items-center justify-center px-3 py-1.5 text-xs font-medium tabular-nums transition-colors hover:bg-white/15 {Math.abs(playbackRate - rate) < 0.01 ? 'text-accent' : 'text-white/90'}"
                      onclick={(e) => {
                        e.stopPropagation();
                        setSpeed(rate);
                      }}
                    >
                      {formatPlaybackSpeed(rate)}
                    </button>
                  {/each}
                </div>
              {/if}
            </div>

            <!-- Mute / Volume -->
            <div class="flex shrink-0 items-center gap-1">
              <button
                type="button"
                class="flex size-8 items-center justify-center rounded-full transition-colors hover:bg-white/15 active:scale-95"
                aria-label={effectiveVolume === 0 ? '取消静音' : '静音'}
                onclick={(e) => {
                  e.stopPropagation();
                  toggleMute();
                }}
              >
                <VolumeIcon size={17} />
              </button>
              <input
                type="range"
                min="0"
                max="1"
                step="0.02"
                aria-label="音量"
                value={effectiveVolume}
                class="h-1 w-14 cursor-pointer accent-white max-sm:hidden"
                onclick={(e) => e.stopPropagation()}
                oninput={(e) => {
                  setVolumeLevel(Number((e.currentTarget as HTMLInputElement).value));
                  scheduleHideControls();
                }}
              />
            </div>

            <!-- Fullscreen toggle -->
            <button
              type="button"
              class="flex size-8 shrink-0 items-center justify-center rounded-full transition-colors hover:bg-white/15 active:scale-95"
              aria-label={isFullscreen ? '退出全屏' : '全屏播放'}
              onclick={(e) => {
                e.stopPropagation();
                void toggleFullscreen();
              }}
            >
              {#if isFullscreen}
                <Minimize size={17} />
              {:else}
                <Maximize size={17} />
              {/if}
            </button>
          </div>
        </div>
      </div>
    {/if}
  </div>
</div>
