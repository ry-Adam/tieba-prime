/**
 * Pure, DOM-free gesture math helpers shared by Lightbox and VideoPlayer.
 */

export interface Point2D {
  x: number;
  y: number;
}

export interface VelocitySample {
  x: number;
  y: number;
  time: number;
}

export interface PanBounds {
  maxX: number;
  maxY: number;
}

export type GestureAxis = 'none' | 'horizontal' | 'vertical';
export type VerticalSide = 'left' | 'right';

export const LIGHTBOX_SWIPE = {
  SLIDE_GAP: 16,
  AXIS_LOCK_PX: 8,
  COMMIT_RATIO: 0.22,
  COMMIT_VELOCITY: 0.35, // px/ms
  EDGE_DAMPING: 0.32,
  DISMISS_THRESHOLD_PX: 120,
  DISMISS_MIN_VELOCITY_DRAG_PX: 36,
  DISMISS_VELOCITY: 0.45, // px/ms
  DISMISS_FADE_DIVISOR: 360,
  DISMISS_SCALE_DIVISOR: 1800,
  MIN_SCALE: 1,
  MAX_SCALE: 6,
  DOUBLE_TAP_SCALE: 2.2,
  DOUBLE_TAP_MS: 320,
  DOUBLE_TAP_DIST_PX: 32,
  SLIDE_ANIMATION_MS: 240,
  LONG_IMAGE_MIN_RATIO: 2.1,
  LONG_IMAGE_VIEWPORT_FACTOR: 1.25,
  LONG_IMAGE_DISMISS_SCROLL_TOP_PX: 2,
} as const;

export const VIDEO_GESTURE = {
  AXIS_LOCK_PX: 10,
  LONG_PRESS_MS: 380,
  LONG_PRESS_SPEED: 2.0,
  DOUBLE_TAP_MS: 280,
  DOUBLE_TAP_DIST_PX: 36,
  MIN_BRIGHTNESS: 0.15,
  MAX_BRIGHTNESS: 1.0,
  MIN_SCALE: 1.0,
  MAX_SCALE: 3.0,
  ZOOM_ACTIVE_THRESHOLD: 1.02,
  CONTROLS_AUTO_HIDE_MS: 3500,
  SEEK_MIN_SPAN_SEC: 30,
  SEEK_MAX_SPAN_SEC: 150,
  SEEK_DEFAULT_SPAN_SEC: 90,
  SEEK_DURATION_RATIO: 0.4,
  VERTICAL_CONTROL_SENSITIVITY: 0.72,
  SPEED_OPTIONS: [0.5, 1.0, 1.25, 1.5, 2.0] as readonly number[],
} as const;

export function clamp(value: number, min: number, max: number): number {
  if (!Number.isFinite(value)) return min;
  if (value < min) return min;
  if (value > max) return max;
  return value;
}

export function distanceBetweenPoints(a: Point2D, b: Point2D): number {
  return Math.hypot(a.x - b.x, a.y - b.y);
}

export function midpointBetweenPoints(a: Point2D, b: Point2D): Point2D {
  return { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 };
}

export function formatMediaTime(seconds: number | null | undefined): string {
  if (seconds === null || seconds === undefined || !Number.isFinite(seconds) || seconds <= 0) {
    return '00:00';
  }
  const total = Math.floor(seconds);
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  const pad = (n: number) => String(n).padStart(2, '0');
  return h > 0 ? `${h}:${pad(m)}:${pad(s)}` : `${pad(m)}:${pad(s)}`;
}

export function formatDurationBadge(seconds: number | null | undefined): string {
  if (seconds === null || seconds === undefined || !Number.isFinite(seconds) || seconds <= 0) {
    return '';
  }
  const total = Math.round(seconds);
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  const pad = (n: number) => String(n).padStart(2, '0');
  return h > 0 ? `${h}:${pad(m)}:${pad(s)}` : `${pad(m)}:${pad(s)}`;
}

export function formatSignedSeconds(deltaSeconds: number): string {
  if (!Number.isFinite(deltaSeconds)) return '0s';
  const rounded = Math.round(deltaSeconds);
  if (rounded === 0) return '0s';
  return rounded > 0 ? `+${rounded}s` : `${rounded}s`;
}

export function detectGestureAxis(
  dx: number,
  dy: number,
  threshold: number = LIGHTBOX_SWIPE.AXIS_LOCK_PX,
  horizontalBias: number = 1.0,
): GestureAxis {
  const absX = Math.abs(dx);
  const absY = Math.abs(dy);
  if (Math.max(absX, absY) < threshold) return 'none';
  return absX >= absY * horizontalBias ? 'horizontal' : 'vertical';
}

export function computePanBounds(
  containerW: number,
  containerH: number,
  contentW: number,
  contentH: number,
  scale: number,
): PanBounds {
  if (scale <= 1) return { maxX: 0, maxY: 0 };
  const safeW = Math.max(0, containerW);
  const safeH = Math.max(0, containerH);
  const baseW = contentW > 0 ? contentW : safeW;
  const baseH = contentH > 0 ? contentH : safeH;
  return {
    maxX: Math.max(0, (baseW * scale - safeW) / 2),
    maxY: Math.max(0, (baseH * scale - safeH) / 2),
  };
}

export function clampPanOffset(offset: Point2D, bounds: PanBounds): Point2D {
  return {
    x: clamp(offset.x, -bounds.maxX, bounds.maxX),
    y: clamp(offset.y, -bounds.maxY, bounds.maxY),
  };
}

export function clampScale(scale: number, minScale: number, maxScale: number): number {
  return clamp(scale, minScale, maxScale);
}

/**
 * Computes pointer/touch velocity in px/ms from a sliding window of recent samples.
 */
export function computeGestureVelocity(
  samples: readonly VelocitySample[],
  windowMs: number = 100,
): { vx: number; vy: number } {
  if (samples.length < 2) return { vx: 0, vy: 0 };
  const newest = samples[samples.length - 1]!;
  let oldest = samples[0]!;
  for (let i = samples.length - 2; i >= 0; i--) {
    const candidate = samples[i]!;
    if (newest.time - candidate.time <= windowMs) {
      oldest = candidate;
    } else {
      break;
    }
  }
  const dt = newest.time - oldest.time;
  if (dt <= 0) return { vx: 0, vy: 0 };
  return {
    vx: (newest.x - oldest.x) / dt,
    vy: (newest.y - oldest.y) / dt,
  };
}

/**
 * Applies rubber-band edge damping when dragging past the first or last slide.
 */
export function applyEdgeDamping(
  dragX: number,
  canGoPrev: boolean,
  canGoNext: boolean,
  damping: number = LIGHTBOX_SWIPE.EDGE_DAMPING,
): number {
  if (dragX > 0 && !canGoPrev) return dragX * damping;
  if (dragX < 0 && !canGoNext) return dragX * damping;
  return dragX;
}

/**
 * Decides whether a horizontal Lightbox swipe should commit to prev (-1), next (1), or snap back (0).
 */
export function resolveLightboxSwipeStep(params: {
  dragX: number;
  viewportWidth: number;
  velocityX: number;
  canGoPrev: boolean;
  canGoNext: boolean;
  commitRatio?: number;
  commitVelocity?: number;
}): -1 | 0 | 1 {
  const {
    dragX,
    viewportWidth,
    velocityX,
    canGoPrev,
    canGoNext,
    commitRatio = LIGHTBOX_SWIPE.COMMIT_RATIO,
    commitVelocity = LIGHTBOX_SWIPE.COMMIT_VELOCITY,
  } = params;
  const thresholdPx = Math.max(1, viewportWidth) * commitRatio;
  if (dragX > 0 && canGoPrev) {
    if (dragX > thresholdPx || velocityX > commitVelocity) return -1;
  } else if (dragX < 0 && canGoNext) {
    if (Math.abs(dragX) > thresholdPx || velocityX < -commitVelocity) return 1;
  }
  return 0;
}

export function computeDismissBackdropOpacity(
  dragY: number,
  divisor: number = LIGHTBOX_SWIPE.DISMISS_FADE_DIVISOR,
  minOpacity: number = 0.12,
): number {
  if (dragY <= 0) return 1;
  return clamp(1 - dragY / Math.max(1, divisor), minOpacity, 1);
}

export function computeDismissScale(
  dragY: number,
  divisor: number = LIGHTBOX_SWIPE.DISMISS_SCALE_DIVISOR,
  minScale: number = 0.82,
): number {
  if (dragY <= 0) return 1;
  return clamp(1 - dragY / Math.max(1, divisor), minScale, 1);
}

export function shouldDismissLightbox(
  dragY: number,
  velocityY: number,
  thresholdPx: number = LIGHTBOX_SWIPE.DISMISS_THRESHOLD_PX,
  minVelocity: number = LIGHTBOX_SWIPE.DISMISS_VELOCITY,
  minVelocityDragPx: number = LIGHTBOX_SWIPE.DISMISS_MIN_VELOCITY_DRAG_PX,
): boolean {
  if (dragY <= 0) return false;
  return dragY > thresholdPx || (dragY > minVelocityDragPx && velocityY > minVelocity);
}

/**
 * Detects tall/long images (chat screenshots, comic strips, long posts) that should
 * fill full viewport width and scroll vertically from the top instead of shrinking
 * into an unreadable strip.
 */
export function isLongImage(
  naturalW: number,
  naturalH: number,
  viewportW: number,
  viewportH: number,
): boolean {
  if (
    !Number.isFinite(naturalW) ||
    !Number.isFinite(naturalH) ||
    !Number.isFinite(viewportW) ||
    !Number.isFinite(viewportH) ||
    naturalW <= 0 ||
    naturalH <= 0 ||
    viewportW <= 0 ||
    viewportH <= 0
  ) {
    return false;
  }
  const imgRatio = naturalH / naturalW;
  const viewportRatio = viewportH / viewportW;
  const threshold = Math.max(
    LIGHTBOX_SWIPE.LONG_IMAGE_MIN_RATIO,
    viewportRatio * LIGHTBOX_SWIPE.LONG_IMAGE_VIEWPORT_FACTOR,
  );
  return imgRatio > threshold;
}

/**
 * Gate for vertical swipe-down-to-dismiss on long images:
 * only allow dismissing when already at the very top (scrollTop <= 2) and dragging down.
 */
export function canDismissLongImageFromScroll(
  isLong: boolean,
  scrollTop: number,
  dragY: number,
  maxScrollTop: number = LIGHTBOX_SWIPE.LONG_IMAGE_DISMISS_SCROLL_TOP_PX,
): boolean {
  if (dragY <= 0) return false;
  if (!isLong) return true;
  return scrollTop <= maxScrollTop;
}

/**
 * Full-width horizontal drag span in seconds for video scrub seeking.
 */
export function computeSeekSpanSeconds(duration: number): number {
  if (!Number.isFinite(duration) || duration <= 0) {
    return VIDEO_GESTURE.SEEK_DEFAULT_SPAN_SEC;
  }
  return clamp(
    duration * VIDEO_GESTURE.SEEK_DURATION_RATIO,
    VIDEO_GESTURE.SEEK_MIN_SPAN_SEC,
    VIDEO_GESTURE.SEEK_MAX_SPAN_SEC,
  );
}

export function computeSeekTarget(
  startTime: number,
  dragX: number,
  containerWidth: number,
  duration: number,
): { targetTime: number; deltaSeconds: number; progress: number } {
  const safeDuration = Number.isFinite(duration) && duration > 0 ? duration : 0;
  const safeStart = clamp(Number.isFinite(startTime) ? startTime : 0, 0, safeDuration);
  const safeWidth = Math.max(1, containerWidth);
  const span = computeSeekSpanSeconds(safeDuration);
  const rawDelta = (dragX / safeWidth) * span;
  const targetTime = clamp(safeStart + rawDelta, 0, safeDuration);
  return {
    targetTime,
    deltaSeconds: targetTime - safeStart,
    progress: safeDuration > 0 ? clamp(targetTime / safeDuration, 0, 1) : 0,
  };
}

export function classifyVerticalSide(clientX: number, rectLeft: number, rectWidth: number): VerticalSide {
  return clientX - rectLeft < Math.max(1, rectWidth) / 2 ? 'left' : 'right';
}

/**
 * Maps vertical drag (up increases, down decreases) to a clamped control value.
 */
export function computeVerticalControlValue(
  startValue: number,
  dragY: number,
  containerHeight: number,
  min: number,
  max: number,
  sensitivity: number = VIDEO_GESTURE.VERTICAL_CONTROL_SENSITIVITY,
): number {
  const range = Math.max(0, max - min);
  const travel = Math.max(1, containerHeight * Math.max(0.05, sensitivity));
  return clamp(startValue + (-dragY / travel) * range, min, max);
}

export function computeBrightnessScrimOpacity(
  brightness: number,
  minBrightness: number = VIDEO_GESTURE.MIN_BRIGHTNESS,
  maxBrightness: number = VIDEO_GESTURE.MAX_BRIGHTNESS,
): number {
  const clamped = clamp(brightness, minBrightness, maxBrightness);
  return clamp(1 - clamped, 0, 1 - minBrightness);
}

export function formatPlaybackSpeed(rate: number): string {
  if (!Number.isFinite(rate) || rate <= 0) return '1.0×';
  return Number.isInteger(rate) ? `${rate.toFixed(1)}×` : `${rate}×`;
}
