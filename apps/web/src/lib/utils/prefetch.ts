import type { Attachment } from 'svelte/attachments';

const HOVER_MS = 100;
/** 触屏要留一点时间分辨点按和滑动，滑走时浏览器会发 pointercancel */
const TOUCH_MS = 40;

/** 鼠标停留或手指按下时提前取数据，点开时多半已经就绪 */
export function prefetchOnIntent(run: () => void): Attachment<HTMLElement> {
  return (node) => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const cancel = () => clearTimeout(timer);
    const after = (ms: number) => {
      cancel();
      timer = setTimeout(run, ms);
    };
    const enter = (e: PointerEvent) => {
      if (e.pointerType === 'mouse') after(HOVER_MS);
    };
    const down = (e: PointerEvent) => {
      if (e.pointerType === 'mouse') {
        cancel();
        run();
      } else after(TOUCH_MS);
    };
    // 手指抬起也会触发 pointerleave，此时是点按而不是滑走，不能取消
    const leave = (e: PointerEvent) => {
      if (e.pointerType === 'mouse') cancel();
    };
    node.addEventListener('pointerenter', enter);
    node.addEventListener('pointerdown', down);
    node.addEventListener('pointerleave', leave);
    node.addEventListener('pointercancel', cancel);
    return () => {
      cancel();
      node.removeEventListener('pointerenter', enter);
      node.removeEventListener('pointerdown', down);
      node.removeEventListener('pointerleave', leave);
      node.removeEventListener('pointercancel', cancel);
    };
  };
}
