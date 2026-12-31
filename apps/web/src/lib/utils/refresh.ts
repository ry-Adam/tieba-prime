export const PULL_REFRESH_EVENT = 'tp:pull-refresh';
export const PULL_REFRESH_STATE_EVENT = 'tp:pull-refresh-state';

function isElementVisible(el: HTMLElement): boolean {
  if (el.getClientRects().length === 0) return false;
  let cur: HTMLElement | null = el;
  while (cur && cur !== document.documentElement) {
    if (cur.hidden) return false;
    if (cur.getAttribute('aria-hidden') === 'true') return false;
    if (cur.classList.contains('invisible')) return false;
    const style = window.getComputedStyle(cur);
    if (style.display === 'none' || style.visibility === 'hidden') return false;
    cur = cur.parentElement;
  }
  return true;
}

/**
 * 触发当前最顶层可见的局部下拉刷新容器（桌面顶栏刷新按钮与 F5 / Ctrl+R 共用）。
 * 若当前视图无可见 `[data-pull-refresh]`，返回 `false` 且不做整页重载。
 */
export function triggerActivePullRefresh(): boolean {
  if (typeof document === 'undefined') return false;
  const candidates = Array.from(
    document.querySelectorAll<HTMLElement>('[data-pull-refresh]'),
  ).filter(isElementVisible);
  if (candidates.length === 0) return false;

  // 若有抽屉或弹窗打开且内部含可见刷新容器，优先触发最顶层的那个
  const overlayCandidates = candidates.filter((el) => Boolean(el.closest('[role="dialog"], aside')));
  const pool = overlayCandidates.length > 0 ? overlayCandidates : candidates;

  // 分屏场景下优先刷新当前焦点所在的面板，否则取最靠后的可见容器
  const active = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  const focused = active ? pool.find((el) => el.contains(active) || el.closest('main')?.contains(active)) : null;
  const target = focused ?? pool[pool.length - 1];
  target.dispatchEvent(new CustomEvent(PULL_REFRESH_EVENT, { bubbles: false }));
  return true;
}
