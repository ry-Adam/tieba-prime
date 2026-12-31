/**
 * 指针拖拽排序，鼠标和触屏共用一套。
 * 拖动中越过相邻项的中线就立刻换位，松手不需要再结算；没超过起步距离时仍算普通点击。
 */
interface ReorderOptions {
  /** 所有可排序项的共同容器 */
  container: HTMLElement;
  /** 可排序项的选择器，顺序与数据一致 */
  item: string;
  axis: 'x' | 'y';
  index: number;
  /** 小于这个位置的项固定不动 */
  min?: number;
  onmove: (from: number, to: number) => void;
  onactive?: (dragging: boolean) => void;
}

const THRESHOLD = 5;

export function startReorder(event: PointerEvent, options: ReorderOptions): void {
  if (event.button !== 0 || !event.isPrimary) return;
  const { container, item, axis, min = 0 } = options;
  const at = (e: PointerEvent) => (axis === 'x' ? e.clientX : e.clientY);
  const origin = at(event);
  const pointer = event.pointerId;
  let index = options.index;
  let active = false;

  const middle = (node: Element) => {
    const rect = node.getBoundingClientRect();
    return axis === 'x' ? rect.left + rect.width / 2 : rect.top + rect.height / 2;
  };

  const move = (e: PointerEvent) => {
    if (e.pointerId !== pointer) return;
    const now = at(e);
    if (!active) {
      if (Math.abs(now - origin) < THRESHOLD) return;
      active = true;
      options.onactive?.(true);
    }
    e.preventDefault();
    const nodes = container.querySelectorAll(item);
    const prev = index > min ? nodes[index - 1] : undefined;
    const next = nodes[index + 1];
    if (prev && now < middle(prev)) options.onmove(index, --index);
    else if (next && now > middle(next)) options.onmove(index, ++index);
  };

  const finish = (e: PointerEvent) => {
    if (e.pointerId !== pointer) return;
    window.removeEventListener('pointermove', move);
    window.removeEventListener('pointerup', finish);
    window.removeEventListener('pointercancel', finish);
    if (!active) return;
    options.onactive?.(false);
    // 松手时浏览器还会补一次 click，拖过之后不应再触发按钮
    const swallow = (click: MouseEvent) => {
      click.preventDefault();
      click.stopPropagation();
    };
    window.addEventListener('click', swallow, { capture: true, once: true });
    setTimeout(() => window.removeEventListener('click', swallow, { capture: true }), 0);
  };

  window.addEventListener('pointermove', move, { passive: false });
  window.addEventListener('pointerup', finish);
  window.addEventListener('pointercancel', finish);
}

export function moved<T>(list: readonly T[], from: number, to: number): T[] {
  const next = [...list];
  next.splice(to, 0, ...next.splice(from, 1));
  return next;
}
