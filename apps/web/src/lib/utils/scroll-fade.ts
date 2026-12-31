/**
 * 横向滚动条的溢出提示：哪一侧还有内容，哪一侧就渐隐（样式见 app.css 的 .scroll-fade）。
 * 同时把鼠标滚轮的纵向滚动转成横向，桌面端不用按住 Shift。
 */
export function scrollFade(node: HTMLElement): () => void {
  node.classList.add('scroll-fade');
  let frame = 0;
  const update = () => {
    frame = 0;
    const max = node.scrollWidth - node.clientWidth;
    const overflowing = max > 1;
    node.dataset.scrollFade = String(overflowing);
    node.dataset.more = [overflowing && node.scrollLeft > 1 && 'start', overflowing && node.scrollLeft < max - 1 && 'end']
      .filter(Boolean)
      .join(' ');
  };
  const queue = () => (frame ||= requestAnimationFrame(update));
  const wheel = (e: WheelEvent) => {
    if (Math.abs(e.deltaY) <= Math.abs(e.deltaX) || node.scrollWidth <= node.clientWidth) return;
    node.scrollLeft += e.deltaY;
    e.preventDefault();
  };

  const resize = new ResizeObserver(queue);
  resize.observe(node);
  const children = new MutationObserver(queue);
  children.observe(node, { childList: true, subtree: true, characterData: true });
  node.addEventListener('scroll', queue, { passive: true });
  node.addEventListener('wheel', wheel, { passive: false });
  update();
  queue();
  return () => {
    cancelAnimationFrame(frame);
    resize.disconnect();
    children.disconnect();
    node.removeEventListener('scroll', queue);
    node.removeEventListener('wheel', wheel);
  };
}
