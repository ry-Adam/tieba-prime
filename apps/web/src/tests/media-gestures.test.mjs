// Run under apps/web: node --test src/tests/media-gestures.test.mjs
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

import {
  LIGHTBOX_SWIPE,
  VIDEO_GESTURE,
  applyEdgeDamping,
  canDismissLongImageFromScroll,
  clamp,
  clampPanOffset,
  clampScale,
  classifyVerticalSide,
  computeBrightnessScrimOpacity,
  computeDismissBackdropOpacity,
  computeDismissScale,
  computeGestureVelocity,
  computePanBounds,
  computeSeekSpanSeconds,
  computeSeekTarget,
  computeVerticalControlValue,
  detectGestureAxis,
  distanceBetweenPoints,
  formatDurationBadge,
  formatMediaTime,
  formatPlaybackSpeed,
  formatSignedSeconds,
  isLongImage,
  midpointBetweenPoints,
  resolveLightboxSwipeStep,
  shouldDismissLightbox,
} from '../lib/utils/media-gestures.ts';

const WEB_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const read = (rel) => fs.readFileSync(path.join(WEB_ROOT, rel), 'utf8');

// ---------------------------------------------------------------------------
// Common math & formatting
// ---------------------------------------------------------------------------

test('clamp handles bounds and non-finite inputs', () => {
  assert.equal(clamp(5, 0, 10), 5);
  assert.equal(clamp(-2, 0, 10), 0);
  assert.equal(clamp(99, 0, 10), 10);
  assert.equal(clamp(Number.NaN, 1, 5), 1);
  assert.equal(clamp(Number.POSITIVE_INFINITY, 1, 5), 1);
});

test('distanceBetweenPoints and midpointBetweenPoints calculate 2D geometry', () => {
  assert.equal(distanceBetweenPoints({ x: 0, y: 0 }, { x: 3, y: 4 }), 5);
  assert.deepEqual(midpointBetweenPoints({ x: 10, y: 20 }, { x: 30, y: 60 }), { x: 20, y: 40 });
});

test('formatMediaTime and formatDurationBadge format durations cleanly', () => {
  assert.equal(formatMediaTime(null), '00:00');
  assert.equal(formatMediaTime(-3), '00:00');
  assert.equal(formatMediaTime(0), '00:00');
  assert.equal(formatMediaTime(65.9), '01:05');
  assert.equal(formatMediaTime(3661), '1:01:01');

  assert.equal(formatDurationBadge(null), '');
  assert.equal(formatDurationBadge(0), '');
  assert.equal(formatDurationBadge(65.6), '01:06');
  assert.equal(formatDurationBadge(3660), '1:01:00');
});

test('formatSignedSeconds and formatPlaybackSpeed produce readable labels', () => {
  assert.equal(formatSignedSeconds(0), '0s');
  assert.equal(formatSignedSeconds(0.4), '0s');
  assert.equal(formatSignedSeconds(12.2), '+12s');
  assert.equal(formatSignedSeconds(-8.4), '-8s');

  assert.equal(formatPlaybackSpeed(1), '1.0×');
  assert.equal(formatPlaybackSpeed(2), '2.0×');
  assert.equal(formatPlaybackSpeed(1.25), '1.25×');
  assert.equal(formatPlaybackSpeed(0), '1.0×');
});

// ---------------------------------------------------------------------------
// Gesture axis lock & velocity
// ---------------------------------------------------------------------------

test('detectGestureAxis locks after threshold and distinguishes horizontal vs vertical', () => {
  assert.equal(detectGestureAxis(4, 5, 8), 'none');
  assert.equal(detectGestureAxis(7.9, -7.9, 8), 'none');
  assert.equal(detectGestureAxis(12, 5, 8), 'horizontal');
  assert.equal(detectGestureAxis(-10, 10, 8), 'horizontal');
  assert.equal(detectGestureAxis(5, 14, 8), 'vertical');
  assert.equal(detectGestureAxis(-3, -10, 10), 'vertical');
});

test('computeGestureVelocity uses recent sliding window and avoids division by zero', () => {
  assert.deepEqual(computeGestureVelocity([]), { vx: 0, vy: 0 });
  assert.deepEqual(computeGestureVelocity([{ x: 0, y: 0, time: 100 }]), { vx: 0, vy: 0 });
  assert.deepEqual(
    computeGestureVelocity([
      { x: 0, y: 0, time: 100 },
      { x: 50, y: 0, time: 100 },
    ]),
    { vx: 0, vy: 0 },
  );

  // Old slow segment before window should be excluded
  const samples = [
    { x: 0, y: 0, time: 0 },
    { x: 10, y: 0, time: 200 },
    { x: 60, y: 20, time: 250 },
  ];
  const v = computeGestureVelocity(samples, 100);
  assert.ok(Math.abs(v.vx - 1.0) < 1e-6);
  assert.ok(Math.abs(v.vy - 0.4) < 1e-6);
});

// ---------------------------------------------------------------------------
// Lightbox 3-slide carousel & swipe-to-dismiss math
// ---------------------------------------------------------------------------

test('applyEdgeDamping tracks 1:1 internally and damps past first/last image', () => {
  assert.equal(applyEdgeDamping(100, true, true), 100);
  assert.equal(applyEdgeDamping(-100, true, true), -100);
  assert.equal(applyEdgeDamping(100, false, true), 100 * LIGHTBOX_SWIPE.EDGE_DAMPING);
  assert.equal(applyEdgeDamping(-100, true, false), -100 * LIGHTBOX_SWIPE.EDGE_DAMPING);
  assert.equal(applyEdgeDamping(50, true, false), 50);
  assert.equal(applyEdgeDamping(-50, false, true), -50);
});

test('resolveLightboxSwipeStep commits by distance (>22%) or velocity (>0.35 px/ms)', () => {
  const vw = 400; // 22% threshold = 88px

  // Distance commit
  assert.equal(resolveLightboxSwipeStep({ dragX: -90, viewportWidth: vw, velocityX: -0.1, canGoPrev: true, canGoNext: true }), 1);
  assert.equal(resolveLightboxSwipeStep({ dragX: 90, viewportWidth: vw, velocityX: 0.1, canGoPrev: true, canGoNext: true }), -1);

  // Short slow drag snaps back
  assert.equal(resolveLightboxSwipeStep({ dragX: -60, viewportWidth: vw, velocityX: -0.2, canGoPrev: true, canGoNext: true }), 0);
  assert.equal(resolveLightboxSwipeStep({ dragX: 60, viewportWidth: vw, velocityX: 0.2, canGoPrev: true, canGoNext: true }), 0);

  // Fast flick commits even below distance threshold
  assert.equal(resolveLightboxSwipeStep({ dragX: -30, viewportWidth: vw, velocityX: -0.5, canGoPrev: true, canGoNext: true }), 1);
  assert.equal(resolveLightboxSwipeStep({ dragX: 30, viewportWidth: vw, velocityX: 0.5, canGoPrev: true, canGoNext: true }), -1);

  // Respects boundary guards
  assert.equal(resolveLightboxSwipeStep({ dragX: 200, viewportWidth: vw, velocityX: 1.2, canGoPrev: false, canGoNext: true }), 0);
  assert.equal(resolveLightboxSwipeStep({ dragX: -200, viewportWidth: vw, velocityX: -1.2, canGoPrev: true, canGoNext: false }), 0);
});

test('vertical swipe-to-dismiss opacity, scale, and threshold helpers behave smoothly', () => {
  assert.equal(computeDismissBackdropOpacity(0), 1);
  assert.equal(computeDismissBackdropOpacity(-20), 1);
  assert.ok(Math.abs(computeDismissBackdropOpacity(180) - 0.5) < 1e-6);
  assert.equal(computeDismissBackdropOpacity(999), 0.12);

  assert.equal(computeDismissScale(0), 1);
  assert.ok(computeDismissScale(180) < 1 && computeDismissScale(180) >= 0.82);

  assert.equal(shouldDismissLightbox(-50, 1.0), false);
  assert.equal(shouldDismissLightbox(125, 0.05), true);
  assert.equal(shouldDismissLightbox(50, 0.6), true);
  assert.equal(shouldDismissLightbox(20, 0.9), false);
  assert.equal(shouldDismissLightbox(80, 0.2), false);
});

test('isLongImage accurately detects tall screenshots and comic strips across viewports', () => {
  // Invalid / zero dimensions return false safely
  assert.equal(isLongImage(0, 1000, 390, 844), false);
  assert.equal(isLongImage(500, 1000, 0, 844), false);
  assert.equal(isLongImage(Number.NaN, 1000, 390, 844), false);

  // Portrait phone (390x844 => ratio 2.164, threshold ~2.705)
  assert.equal(isLongImage(1080, 1920, 390, 844), false); // standard 9:16
  assert.equal(isLongImage(1080, 2400, 390, 844), false); // tall phone screenshot, fits nicely
  assert.equal(isLongImage(1080, 3600, 390, 844), true); // long chat screenshot
  assert.equal(isLongImage(800, 4200, 390, 844), true); // comic strip / long post

  // Landscape desktop (1280x720 => ratio 0.5625, threshold clamps to 2.1)
  assert.equal(isLongImage(1000, 2000, 1280, 720), false); // 2.0 <= 2.1
  assert.equal(isLongImage(1000, 2200, 1280, 720), true); // 2.2 > 2.1
  assert.equal(isLongImage(1920, 1080, 1280, 720), false); // landscape image
});

test('canDismissLongImageFromScroll gates vertical dismiss at scrollTop <= 2', () => {
  // Non-long image always allows downward dismiss
  assert.equal(canDismissLongImageFromScroll(false, 0, 40), true);
  assert.equal(canDismissLongImageFromScroll(false, 500, 40), true);
  assert.equal(canDismissLongImageFromScroll(false, 0, -20), false);

  // Long image only allows downward dismiss when at the very top (scrollTop <= 2)
  assert.equal(canDismissLongImageFromScroll(true, 0, 40), true);
  assert.equal(canDismissLongImageFromScroll(true, 2, 40), true);
  assert.equal(canDismissLongImageFromScroll(true, 2.1, 40), false);
  assert.equal(canDismissLongImageFromScroll(true, 180, 40), false);
  assert.equal(canDismissLongImageFromScroll(true, 0, -10), false);
  assert.equal(canDismissLongImageFromScroll(true, 0, 0), false);
});

test('pan bounds and scale clamping stay strictly constrained', () => {
  assert.deepEqual(computePanBounds(400, 800, 400, 600, 1), { maxX: 0, maxY: 0 });
  assert.deepEqual(computePanBounds(400, 800, 400, 600, 2), { maxX: 200, maxY: 200 });
  assert.deepEqual(computePanBounds(400, 800, 300, 200, 1.5), { maxX: 25, maxY: 0 });

  assert.deepEqual(clampPanOffset({ x: 350, y: -250 }, { maxX: 200, maxY: 120 }), { x: 200, y: -120 });
  assert.equal(clampScale(0.5, 1, 3), 1);
  assert.equal(clampScale(2.4, 1, 3), 2.4);
  assert.equal(clampScale(5.0, 1, 3), 3);
});

// ---------------------------------------------------------------------------
// Bilibili-style video gesture math
// ---------------------------------------------------------------------------

test('computeSeekSpanSeconds clamps duration * 0.4 into [30, 150]', () => {
  assert.equal(computeSeekSpanSeconds(0), VIDEO_GESTURE.SEEK_DEFAULT_SPAN_SEC);
  assert.equal(computeSeekSpanSeconds(Number.NaN), VIDEO_GESTURE.SEEK_DEFAULT_SPAN_SEC);
  assert.equal(computeSeekSpanSeconds(40), 30);
  assert.equal(computeSeekSpanSeconds(200), 80);
  assert.equal(computeSeekSpanSeconds(600), 150);
});

test('computeSeekTarget maps horizontal drag smoothly and clamps to [0, duration]', () => {
  // duration=200 => span=80s across 400px width => 0.2s per px
  const forward = computeSeekTarget(50, 100, 400, 200);
  assert.ok(Math.abs(forward.targetTime - 70) < 1e-6);
  assert.ok(Math.abs(forward.deltaSeconds - 20) < 1e-6);
  assert.ok(Math.abs(forward.progress - 0.35) < 1e-6);

  const clampedLow = computeSeekTarget(10, -200, 400, 200);
  assert.equal(clampedLow.targetTime, 0);
  assert.equal(clampedLow.deltaSeconds, -10);
  assert.equal(clampedLow.progress, 0);

  const clampedHigh = computeSeekTarget(190, 200, 400, 200);
  assert.equal(clampedHigh.targetTime, 200);
  assert.equal(clampedHigh.deltaSeconds, 10);
  assert.equal(clampedHigh.progress, 1);
});

test('classifyVerticalSide splits video stage accurately into left (brightness) and right (volume)', () => {
  assert.equal(classifyVerticalSide(50, 0, 400), 'left');
  assert.equal(classifyVerticalSide(199, 0, 400), 'left');
  assert.equal(classifyVerticalSide(200, 0, 400), 'right');
  assert.equal(classifyVerticalSide(350, 100, 400), 'right');
  assert.equal(classifyVerticalSide(250, 100, 400), 'left');
});

test('computeVerticalControlValue increases on upward drag and decreases on downward drag', () => {
  // Height 400, sensitivity 0.72 => travel 288px for full range
  const raisedVol = computeVerticalControlValue(0.5, -144, 400, 0, 1, 0.72);
  assert.ok(Math.abs(raisedVol - 1.0) < 1e-6);

  const loweredVol = computeVerticalControlValue(0.5, 144, 400, 0, 1, 0.72);
  assert.ok(Math.abs(loweredVol - 0.0) < 1e-6);

  const minBrightness = computeVerticalControlValue(0.5, 500, 400, 0.15, 1.0, 0.72);
  assert.equal(minBrightness, 0.15);

  const maxBrightness = computeVerticalControlValue(0.5, -500, 400, 0.15, 1.0, 0.72);
  assert.equal(maxBrightness, 1.0);
});

test('computeBrightnessScrimOpacity maps brightness [0.15, 1.0] to scrim [0.85, 0]', () => {
  assert.ok(Math.abs(computeBrightnessScrimOpacity(1.0) - 0) < 1e-6);
  assert.ok(Math.abs(computeBrightnessScrimOpacity(0.6) - 0.4) < 1e-6);
  assert.ok(Math.abs(computeBrightnessScrimOpacity(0.15) - 0.85) < 1e-6);
  assert.ok(Math.abs(computeBrightnessScrimOpacity(0.01) - 0.85) < 1e-6);
});

// ---------------------------------------------------------------------------
// Component contract guards
// ---------------------------------------------------------------------------

test('Lightbox preserves required features and uses keyed 3-slide carousel', () => {
  const lightbox = read('lib/components/overlays/Lightbox.svelte');
  assert.match(lightbox, /role="dialog"[\s\S]{0,40}aria-modal="true"/);
  assert.match(lightbox, /\{@attach lockScrollBleed\}/);
  assert.match(lightbox, /dataUrlToBlob/);
  assert.match(lightbox, /copyText\(current/);
  assert.match(lightbox, /saveBlob/);
  assert.match(lightbox, /\{#each visibleSlides as slide \(slide\.idx\)\}/);
  assert.match(lightbox, /translate3d\(\{trackX\}px, 0, 0\)/);
  assert.match(lightbox, /DOUBLE_TAP_SCALE/);
  assert.match(lightbox, /isLongImage/);
  assert.match(lightbox, /canDismissLongImageFromScroll/);
  assert.match(lightbox, /items-start justify-center overflow-x-hidden overflow-y-auto overscroll-contain/);
  assert.match(lightbox, /h-auto w-full/);
  assert.equal(LIGHTBOX_SWIPE.DOUBLE_TAP_SCALE, 2.2);
  assert.equal(LIGHTBOX_SWIPE.SLIDE_GAP, 16);
  assert.equal(LIGHTBOX_SWIPE.LONG_IMAGE_DISMISS_SCROLL_TOP_PX, 2);
});

test('VideoPlayer implements Bilibili gestures, zoom reset, speed options, and scroll lock', () => {
  const video = read('lib/components/browse/VideoPlayer.svelte');
  assert.match(video, /lockScrollBleed/);
  assert.match(video, /touch-none/);
  assert.match(video, /passive: false/);
  assert.match(video, /2\.0× 倍速播放中/);
  assert.match(video, /重置缩放/);
  assert.match(video, /ui\.pushLayer\('video-fullscreen'/);
  assert.match(video, /VIDEO_GESTURE\.SPEED_OPTIONS/);
  assert.deepEqual([...VIDEO_GESTURE.SPEED_OPTIONS], [0.5, 1.0, 1.25, 1.5, 2.0]);
  assert.equal(VIDEO_GESTURE.LONG_PRESS_MS, 380);
  assert.equal(VIDEO_GESTURE.CONTROLS_AUTO_HIDE_MS, 3500);
});
