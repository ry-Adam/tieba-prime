const IME_POST_COMPOSITION_COOLDOWN_MS = 40;
let lastCompositionEndAt = -Infinity;
let imeTrackerInstalled = false;

function nowMs(): number {
  return typeof performance !== 'undefined' ? performance.now() : Date.now();
}

function ensureImeTracker(): void {
  if (imeTrackerInstalled || typeof document === 'undefined') return;
  imeTrackerInstalled = true;
  document.addEventListener(
    'compositionend',
    () => {
      lastCompositionEndAt = nowMs();
    },
    true,
  );
}

ensureImeTracker();

/**
 * 判断键盘事件是否处于输入法组合（IME composition）阶段：
 * - 标准 `event.isComposing`（Chrome / Firefox / Gboard）
 * - 传统 `event.keyCode === 229`（旧版 WebView / 部分安卓输入法）
 * - Safari / 搜狗 / 百度输入法 quirk：`compositionend` 后数毫秒内补发一条
 *   `isComposing === false` 的 Enter，通过 40ms 冷却窗拦截误提交。
 */
export function isImeComposing(event: KeyboardEvent): boolean {
  ensureImeTracker();
  if (event.isComposing || event.keyCode === 229) return true;
  if (event.key === 'Enter' || event.keyCode === 13) {
    const elapsed = nowMs() - lastCompositionEndAt;
    if (elapsed >= 0 && elapsed <= IME_POST_COMPOSITION_COOLDOWN_MS) return true;
  }
  return false;
}

/**
 * 阻止模态抽屉/弹窗内的鼠标滚轮在内容无溢出或已到顶/底边界时向底层页面穿透（scroll-bleed）。
 * 浏览器原生的 `overscroll-behavior: contain` 仅在容器本身可滚动（scrollHeight > clientHeight）时生效，
 * 当内容较少或指针位于标题栏/底栏/遮罩层时滚轮仍会穿透到底层页面，因此需按祖先可滚容器精确拦截。
 */
export function preventOverlayScrollBleed(e: WheelEvent, root: HTMLElement | null | undefined): void {
  if (!root || e.ctrlKey) return;
  let el: Element | null = e.target instanceof Element ? e.target : null;
  while (el && el !== root) {
    if (el instanceof HTMLElement) {
      const style = getComputedStyle(el);
      const canScrollY =
        (style.overflowY === 'auto' || style.overflowY === 'scroll') &&
        el.scrollHeight > el.clientHeight + 1;
      if (canScrollY && e.deltaY !== 0) {
        const atTop = el.scrollTop <= 0;
        const atBottom = el.scrollTop + el.clientHeight >= el.scrollHeight - 1;
        if ((e.deltaY < 0 && !atTop) || (e.deltaY > 0 && !atBottom)) return;
      }
      const canScrollX =
        (style.overflowX === 'auto' || style.overflowX === 'scroll') &&
        el.scrollWidth > el.clientWidth + 1;
      if (canScrollX && e.deltaX !== 0) {
        const atLeft = el.scrollLeft <= 0;
        const atRight = el.scrollLeft + el.clientWidth >= el.scrollWidth - 1;
        if ((e.deltaX < 0 && !atLeft) || (e.deltaX > 0 && !atRight)) return;
      }
    }
    el = el.parentElement;
  }
  e.preventDefault();
}

/**
 * Svelte 5 attachment (`{@attach lockScrollBleed}`)：以 `{ passive: false }` 直接挂在浮层元素上，
 * 绕开 Svelte 5 `onwheel` 委托到 `document` 被 Chromium 自动降级为 passive 导致 `preventDefault()` 被忽略的问题。
 */
export function lockScrollBleed(node: HTMLElement): () => void {
  const handler = (e: WheelEvent) => preventOverlayScrollBleed(e, node);
  node.addEventListener('wheel', handler, { passive: false });
  return () => {
    node.removeEventListener('wheel', handler);
  };
}

const NON_TEXT_INPUT_TYPES = new Set([
  'checkbox',
  'radio',
  'button',
  'submit',
  'reset',
  'range',
  'color',
  'file',
  'hidden',
  'image',
]);

/** 判断元素是否为可唤起软键盘的文本输入控件。 */
export function isTextEditableElement(el: Element | null): el is HTMLElement {
  if (!(el instanceof HTMLElement)) return false;
  if (el.isContentEditable) return true;
  if (el.tagName === 'TEXTAREA') {
    const ta = el as HTMLTextAreaElement;
    return !ta.disabled && !ta.readOnly;
  }
  if (el.tagName === 'INPUT') {
    const input = el as HTMLInputElement;
    if (input.disabled || input.readOnly) return false;
    return !NON_TEXT_INPUT_TYPES.has((input.type || 'text').toLowerCase());
  }
  return false;
}

function isFocusableForImeScroll(el: Element | null): el is HTMLElement {
  if (!(el instanceof HTMLElement)) return false;
  if (el.tagName === 'SELECT') return !(el as HTMLSelectElement).disabled;
  return isTextEditableElement(el);
}

function getVisibleViewportBounds(): { top: number; bottom: number; height: number } {
  const vv = window.visualViewport;
  if (vv) {
    return {
      top: vv.offsetTop,
      bottom: vv.offsetTop + vv.height,
      height: vv.height,
    };
  }
  return { top: 0, bottom: window.innerHeight, height: window.innerHeight };
}

function findScrollableAncestor(el: HTMLElement): HTMLElement | null {
  let node = el.parentElement;
  while (node && node !== document.body && node !== document.documentElement) {
    const style = getComputedStyle(node);
    const overflowY = style.overflowY;
    if (
      (overflowY === 'auto' || overflowY === 'scroll' || overflowY === 'overlay') &&
      node.scrollHeight > node.clientHeight + 1
    ) {
      return node;
    }
    node = node.parentElement;
  }
  return null;
}

function scrollElementIntoSafeView(el: HTMLElement): void {
  if (!el.isConnected || !isFocusableForImeScroll(document.activeElement)) return;
  if (document.activeElement !== el) return;
  const { top: vvTop, bottom: vvBottom, height: vvHeight } = getVisibleViewportBounds();
  // 仅在短视口/软键盘缩窄视口，或输入框当前已被裁剪在可视区外时触发滚动
  const rect = el.getBoundingClientRect();
  const safeTop = vvTop + 12;
  const safeBottom = vvBottom - 12;
  const clipped = rect.top < safeTop || rect.bottom > safeBottom;
  const shortOrIme = vvHeight <= 520 || vvHeight < window.innerHeight - 100;
  if (!clipped && !shortOrIme) return;
  if (!clipped) return;

  try {
    el.scrollIntoView({ block: 'center', inline: 'nearest', behavior: 'instant' });
  } catch {
    el.scrollIntoView({ block: 'center', inline: 'nearest' });
  }

  // 若外层容器存在 sticky 顶栏/底栏或 scrollIntoView 后仍略微越界，手动微调最近可滚动祖先的 scrollTop
  const after = el.getBoundingClientRect();
  if (after.top < safeTop || after.bottom > safeBottom) {
    const scroller = findScrollableAncestor(el);
    if (scroller) {
      const targetTop =
        after.height >= safeBottom - safeTop
          ? scroller.scrollTop + (after.top - safeTop)
          : scroller.scrollTop + ((after.top + after.bottom) / 2 - (safeTop + safeBottom) / 2);
      scroller.scrollTop = Math.max(0, targetTop);
    }
  }
}

/**
 * 全局监听焦点进入与视口收缩（Android adjustResize / iOS visualViewport），
 * 在软键盘弹起后确保当前聚焦的输入控件落在可见视口区域内。
 */
export function keepFocusedInputInView(): () => void {
  if (typeof window === 'undefined' || typeof document === 'undefined') {
    return () => {};
  }
  let rafId = 0;
  let timerId = 0;

  const cancelPending = () => {
    if (rafId) {
      cancelAnimationFrame(rafId);
      rafId = 0;
    }
    if (timerId) {
      window.clearTimeout(timerId);
      timerId = 0;
    }
  };

  const scheduleEnsure = () => {
    const active = document.activeElement;
    if (!isFocusableForImeScroll(active)) return;
    cancelPending();
    rafId = requestAnimationFrame(() => {
      rafId = 0;
      scrollElementIntoSafeView(active);
    });
    timerId = window.setTimeout(() => {
      timerId = 0;
      scrollElementIntoSafeView(active);
    }, 80);
  };

  const onFocusIn = () => scheduleEnsure();
  const onFocusOut = () => cancelPending();
  const onViewportChange = () => scheduleEnsure();

  document.addEventListener('focusin', onFocusIn, true);
  document.addEventListener('focusout', onFocusOut, true);
  window.addEventListener('resize', onViewportChange);
  const vv = window.visualViewport;
  vv?.addEventListener('resize', onViewportChange);
  vv?.addEventListener('scroll', onViewportChange);

  return () => {
    cancelPending();
    document.removeEventListener('focusin', onFocusIn, true);
    document.removeEventListener('focusout', onFocusOut, true);
    window.removeEventListener('resize', onViewportChange);
    vv?.removeEventListener('resize', onViewportChange);
    vv?.removeEventListener('scroll', onViewportChange);
  };
}
