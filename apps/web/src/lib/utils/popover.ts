/** 检测当前浏览器/WebView 是否原生支持 HTML Popover API（Android 14 自带 Chromium 113 不支持）。 */
export function supportsPopover(el?: HTMLElement | null): boolean {
  if (typeof HTMLElement === 'undefined') return false;
  const proto = HTMLElement.prototype as HTMLElement & { showPopover?: unknown };
  const target = el as (HTMLElement & { showPopover?: unknown }) | null | undefined;
  return typeof (target ? target.showPopover : proto.showPopover) === 'function';
}

export function isPopoverOpenSafe(el: HTMLElement | null | undefined): boolean {
  if (!el || !supportsPopover(el)) return false;
  try {
    return el.matches(':popover-open');
  } catch {
    return false;
  }
}

export function showPopoverSafe(el: HTMLElement | null | undefined): boolean {
  if (!el || !supportsPopover(el)) return false;
  try {
    if (!el.matches(':popover-open')) el.showPopover();
    return true;
  } catch {
    return false;
  }
}

export function hidePopoverSafe(el: HTMLElement | null | undefined): void {
  if (!el || !supportsPopover(el)) return;
  try {
    if (el.matches(':popover-open')) el.hidePopover();
  } catch {
    // 兼容部分低版本 WebView 无效伪类或状态异常
  }
}
