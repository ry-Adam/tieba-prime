export interface LongPressPoint {
  x: number;
  y: number;
}

export interface LongPressOptions {
  /** 触发长按时的回调（屏幕视口坐标） */
  onTrigger: (point: LongPressPoint) => void;
  /** 触发延迟（毫秒），默认 480ms */
  delayMs?: number;
  /** 允许的抖动位移（像素），超出即视为滚动并立即取消，默认 10px */
  moveThresholdPx?: number;
  /** 长按触发后忽略紧随其后的合成 click 的窗口（毫秒），默认 400ms */
  clickSuppressMs?: number;
  /** 是否禁用长按 */
  disabled?: boolean;
  /** 额外需要忽略的最近祖先选择器（如楼层内嵌的楼中楼行 `[data-cid]`） */
  ignoreClosest?: string;
}

export const LONG_PRESS_DEFAULTS = {
  delayMs: 480,
  moveThresholdPx: 10,
  clickSuppressMs: 400,
} as const;

export const INTERACTIVE_LONG_PRESS_SELECTOR =
  'a, button, input, textarea, select, img, video, [data-no-long-press]';

type TimerHandle = ReturnType<typeof setTimeout>;

export interface LongPressControllerDeps {
  setTimer?: (fn: () => void, ms: number) => TimerHandle;
  clearTimer?: (handle: TimerHandle) => void;
  now?: () => number;
  vibrate?: (ms: number) => void;
  isInteractive?: (target: EventTarget | null, ignoreClosest?: string) => boolean;
  hasSelection?: () => boolean;
}

/** 判断事件目标是否落在交互控件或显式排除区域内 */
export function isInteractiveTarget(target: EventTarget | null, ignoreClosest?: string): boolean {
  if (!target || typeof (target as { closest?: unknown }).closest !== 'function') return false;
  const el = target as unknown as { closest(selector: string): unknown };
  if (el.closest(INTERACTIVE_LONG_PRESS_SELECTOR)) return true;
  if (ignoreClosest && el.closest(ignoreClosest)) return true;
  return false;
}

/** 判断当前是否有非空文字选区（避免与划词复制冲突） */
export function hasActiveTextSelection(
  getSelection: () => { toString(): string } | null = () =>
    typeof window !== 'undefined' ? window.getSelection() : null,
): boolean {
  try {
    const text = getSelection()?.toString() ?? '';
    return text.trim().length > 0;
  } catch {
    return false;
  }
}

export interface LongPressController {
  start(
    point: LongPressPoint,
    target: EventTarget | null,
    meta?: { touchCount?: number; pointerType?: string },
  ): boolean;
  move(point: LongPressPoint): boolean;
  cancel(): void;
  isActive(): boolean;
  isSuppressingClick(nowMs?: number): boolean;
  shouldSuppressClick(nowMs?: number): boolean;
  update(next: LongPressOptions): void;
  destroy(): void;
}

/** 纯状态长按控制器：无 DOM 全局硬依赖，便于在 Node 中做确定性单测 */
export function createLongPressController(
  initialOptions: LongPressOptions,
  deps: LongPressControllerDeps = {},
): LongPressController {
  let options = initialOptions;
  const setTimer = deps.setTimer ?? ((fn, ms) => setTimeout(fn, ms));
  const clearTimer = deps.clearTimer ?? ((handle) => clearTimeout(handle));
  const now = deps.now ?? (() => Date.now());
  const vibrate =
    deps.vibrate ??
    ((ms: number) => {
      try {
        if (typeof navigator !== 'undefined' && typeof navigator.vibrate === 'function') {
          navigator.vibrate(ms);
        }
      } catch {
        // 忽略不支持或受限的震动调用
      }
    });
  const isInteractive = deps.isInteractive ?? isInteractiveTarget;
  const hasSelection = deps.hasSelection ?? hasActiveTextSelection;

  let timer: TimerHandle | null = null;
  let origin: LongPressPoint | null = null;
  let suppressUntil = 0;

  const clearPendingTimer = () => {
    if (timer !== null) {
      clearTimer(timer);
      timer = null;
    }
    origin = null;
  };

  return {
    start(point, target, meta) {
      if (options.disabled) return false;
      if (meta?.touchCount !== undefined && meta.touchCount !== 1) {
        clearPendingTimer();
        return false;
      }
      if (meta?.pointerType !== undefined && meta.pointerType !== 'touch') {
        return false;
      }
      if (isInteractive(target, options.ignoreClosest) || hasSelection()) {
        clearPendingTimer();
        return false;
      }

      clearPendingTimer();
      origin = { x: point.x, y: point.y };
      const delayMs = options.delayMs ?? LONG_PRESS_DEFAULTS.delayMs;
      const suppressMs = options.clickSuppressMs ?? LONG_PRESS_DEFAULTS.clickSuppressMs;

      timer = setTimer(() => {
        timer = null;
        const triggerPoint = origin ?? { x: point.x, y: point.y };
        origin = null;
        if (options.disabled || hasSelection()) return;
        suppressUntil = now() + suppressMs;
        vibrate(12);
        options.onTrigger(triggerPoint);
      }, delayMs);

      return true;
    },

    move(point) {
      if (!origin || timer === null) return false;
      const threshold = options.moveThresholdPx ?? LONG_PRESS_DEFAULTS.moveThresholdPx;
      const distance = Math.hypot(point.x - origin.x, point.y - origin.y);
      if (distance > threshold) {
        clearPendingTimer();
        return true;
      }
      return false;
    },

    cancel() {
      clearPendingTimer();
    },

    isActive() {
      return timer !== null;
    },

    isSuppressingClick(nowMs = now()) {
      return suppressUntil > 0 && nowMs <= suppressUntil;
    },

    shouldSuppressClick(nowMs = now()) {
      if (suppressUntil > 0 && nowMs <= suppressUntil) {
        suppressUntil = 0;
        return true;
      }
      suppressUntil = 0;
      return false;
    },

    update(next) {
      options = next;
      if (next.disabled) clearPendingTimer();
    },

    destroy() {
      clearPendingTimer();
      suppressUntil = 0;
    },
  };
}

/**
 * Svelte action：在触摸设备上长按回复/楼中楼打开简易菜单。
 * - 使用 passive 监听器，绝不阻塞纵向滚动；
 * - 移动超过阈值（默认 10px）、多指触控、早松手或有选区时立即取消；
 * - 触发后吞掉紧随其后的单次合成 click，避免松手误触发回复/跳转。
 */
export function longPress(node: HTMLElement, options: LongPressOptions) {
  const controller = createLongPressController(options);
  let activeSource: 'touch' | 'pointer' | null = null;
  let lastTouchEndAt = 0;

  const onTouchStart = (e: TouchEvent) => {
    if (e.touches.length !== 1) {
      controller.cancel();
      activeSource = null;
      return;
    }
    const touch = e.touches[0];
    if (
      controller.start(
        { x: touch.clientX, y: touch.clientY },
        e.target,
        { touchCount: e.touches.length },
      )
    ) {
      activeSource = 'touch';
    }
  };

  const onTouchMove = (e: TouchEvent) => {
    if (activeSource !== 'touch') return;
    if (e.touches.length !== 1) {
      controller.cancel();
      activeSource = null;
      return;
    }
    const touch = e.touches[0];
    if (controller.move({ x: touch.clientX, y: touch.clientY })) {
      activeSource = null;
    }
  };

  const onTouchEnd = () => {
    if (activeSource !== 'touch') return;
    controller.cancel();
    activeSource = null;
    lastTouchEndAt = Date.now();
  };

  const onPointerDown = (e: PointerEvent) => {
    if (e.pointerType !== 'touch' || activeSource === 'touch') return;
    if (
      controller.start(
        { x: e.clientX, y: e.clientY },
        e.target,
        { pointerType: e.pointerType },
      )
    ) {
      activeSource = 'pointer';
    }
  };

  const onPointerMove = (e: PointerEvent) => {
    if (activeSource !== 'pointer' || e.pointerType !== 'touch') return;
    if (controller.move({ x: e.clientX, y: e.clientY })) {
      activeSource = null;
    }
  };

  const onPointerEnd = (e: PointerEvent) => {
    if (activeSource !== 'pointer' || e.pointerType !== 'touch') return;
    controller.cancel();
    activeSource = null;
    lastTouchEndAt = Date.now();
  };

  const onClickCapture = (e: MouseEvent) => {
    if (controller.shouldSuppressClick()) {
      e.preventDefault();
      e.stopPropagation();
      e.stopImmediatePropagation();
    }
  };

  const onContextMenuCapture = (e: MouseEvent) => {
    const recentTouch = activeSource !== null || controller.isSuppressingClick() || Date.now() - lastTouchEndAt < 120;
    if (recentTouch && !isInteractiveTarget(e.target, options.ignoreClosest)) {
      e.preventDefault();
    }
  };

  node.addEventListener('touchstart', onTouchStart, { passive: true });
  node.addEventListener('touchmove', onTouchMove, { passive: true });
  node.addEventListener('touchend', onTouchEnd, { passive: true });
  node.addEventListener('touchcancel', onTouchEnd, { passive: true });
  node.addEventListener('pointerdown', onPointerDown, { passive: true });
  node.addEventListener('pointermove', onPointerMove, { passive: true });
  node.addEventListener('pointerup', onPointerEnd, { passive: true });
  node.addEventListener('pointercancel', onPointerEnd, { passive: true });
  node.addEventListener('click', onClickCapture, { capture: true });
  node.addEventListener('contextmenu', onContextMenuCapture, { capture: true });

  return {
    update(next: LongPressOptions) {
      options = next;
      controller.update(next);
    },
    destroy() {
      controller.destroy();
      node.removeEventListener('touchstart', onTouchStart);
      node.removeEventListener('touchmove', onTouchMove);
      node.removeEventListener('touchend', onTouchEnd);
      node.removeEventListener('touchcancel', onTouchEnd);
      node.removeEventListener('pointerdown', onPointerDown);
      node.removeEventListener('pointermove', onPointerMove);
      node.removeEventListener('pointerup', onPointerEnd);
      node.removeEventListener('pointercancel', onPointerEnd);
      node.removeEventListener('click', onClickCapture, { capture: true });
      node.removeEventListener('contextmenu', onContextMenuCapture, { capture: true });
    },
  };
}

/** Svelte 5 attachment 封装（避免 `use:` action 弃用警告） */
export function attachLongPress(options: LongPressOptions) {
  return (node: HTMLElement) => {
    const action = longPress(node, options);
    return () => action.destroy();
  };
}
