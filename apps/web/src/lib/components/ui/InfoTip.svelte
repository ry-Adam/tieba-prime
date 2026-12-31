<script lang="ts">
  import { hidePopoverSafe, showPopoverSafe, supportsPopover } from '$lib/utils/popover';

  /**
   * 极简 16px 圆环提示按钮（默认 `i` 说明 / `warn` 琥珀色 `!` 风险提醒）。
   * 优先使用浏览器 top-layer `popover="manual"` 渲染，避免被 overflow 或 dialog 裁切；
   * 若运行环境不支持 Popover API，则自动退化为 `position: fixed` 高层级浮层。
   */
  const popoverOk = supportsPopover();
  interface Props {
    text: string;
    variant?: 'info' | 'warn';
    label?: string;
  }

  let { text, variant = 'info', label }: Props = $props();
  const isWarn = $derived(variant === 'warn');
  const resolvedLabel = $derived(label ?? (isWarn ? '注意事项' : '查看说明'));
  const tipId = $props.id();

  let btn = $state<HTMLButtonElement | null>(null);
  let pop = $state<HTMLDivElement | null>(null);
  let open = $state(false);
  let top = $state(0);
  let left = $state(0);
  let arrowX = $state(120);
  let below = $state(false);

  const MAX_POP_W = 272;
  const GAP = 10;
  const EDGE = 8;

  function place() {
    if (!btn) return;
    const r = btn.getBoundingClientRect();
    const vw = window.innerWidth;
    const vh = window.innerHeight;
    const maxW = Math.min(MAX_POP_W, vw - EDGE * 2);
    const popW = pop ? Math.min(pop.offsetWidth || maxW, maxW) : maxW;
    const popH = pop?.offsetHeight || 72;

    const cx = r.left + r.width / 2;
    let l = cx - popW / 2;
    l = Math.max(EDGE, Math.min(l, vw - popW - EDGE));
    left = l;
    arrowX = Math.max(12, Math.min(cx - l, popW - 12));

    const spaceAbove = r.top - EDGE;
    const spaceBelow = vh - r.bottom - EDGE;
    below = spaceAbove < popH + GAP && spaceBelow >= spaceAbove;
    top = below ? r.bottom + GAP : r.top - GAP;
  }

  let pinned = $state(false);

  function show() {
    open = true;
  }

  function hide() {
    open = false;
    pinned = false;
  }

  $effect(() => {
    if (!open || !pop) return;
    const el = pop;
    if (popoverOk) showPopoverSafe(el);
    place();
    const raf = requestAnimationFrame(place);

    const onScroll = () => hide();
    const onResize = () => hide();
    const onPointerDown = (e: PointerEvent) => {
      const target = e.target as Node | null;
      if (target && (btn?.contains(target) || el.contains(target))) return;
      hide();
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && open) {
        e.preventDefault();
        e.stopPropagation();
        hide();
      }
    };

    window.addEventListener('scroll', onScroll, true);
    window.addEventListener('resize', onResize);
    window.addEventListener('pointerdown', onPointerDown, true);
    window.addEventListener('keydown', onKeyDown, true);

    return () => {
      cancelAnimationFrame(raf);
      window.removeEventListener('scroll', onScroll, true);
      window.removeEventListener('resize', onResize);
      window.removeEventListener('pointerdown', onPointerDown, true);
      window.removeEventListener('keydown', onKeyDown, true);
      if (popoverOk) hidePopoverSafe(el);
    };
  });
</script>

<button
  bind:this={btn}
  type="button"
  class={['info-tip', isWarn && 'warn']}
  aria-label={resolvedLabel}
  aria-describedby={open ? tipId : undefined}
  onmouseenter={show}
  onmouseleave={() => {
    if (!pinned) hide();
  }}
  onfocus={show}
  onblur={() => {
    if (!pinned) hide();
  }}
  onclick={(e) => {
    e.preventDefault();
    e.stopPropagation();
    if (pinned) {
      hide();
    } else {
      pinned = true;
      show();
    }
  }}
  onkeydown={(e) => {
    if (e.key === 'Escape' && open) {
      e.preventDefault();
      e.stopPropagation();
      hide();
    }
  }}
>{isWarn ? '!' : 'i'}</button>

{#if open}
  <div
    bind:this={pop}
    id={tipId}
    popover={popoverOk ? 'manual' : undefined}
    role="tooltip"
    class={['info-tip-pop', below && 'below', isWarn && 'warn']}
    style:left="{left}px"
    style:top="{top}px"
    style:right="auto"
    style:bottom="auto"
    style:max-width="{MAX_POP_W}px"
    style:--ax="{arrowX}px"
    style:transform={below ? 'none' : 'translateY(-100%)'}
  >
    {text}
  </div>
{/if}

<style>
  .info-tip {
    position: relative;
    display: inline-grid;
    place-items: center;
    flex: none;
    width: 16px;
    height: 16px;
    padding: 0;
    margin: 0;
    border-radius: 9999px;
    border: 1.5px solid var(--ink-3);
    background: transparent;
    color: var(--ink-2);
    font: italic 700 10.5px/1 Georgia, 'Times New Roman', serif;
    vertical-align: middle;
    cursor: help;
    transition:
      border-color 0.14s ease,
      color 0.14s ease,
      background-color 0.14s ease;
  }

  /* 扩展触屏点击热区至 36x36，不改变视觉上的 16px 圆环图标 */
  .info-tip::after {
    content: '';
    position: absolute;
    inset: -10px;
  }

  /* 触屏扩大透明点按热区，视觉仍保持 16px 精致圆环 */
  @media (pointer: coarse) {
    .info-tip::before {
      content: '';
      position: absolute;
      inset: -10px;
    }
  }

  .info-tip:hover,
  .info-tip:focus-visible {
    border-color: var(--accent-text);
    color: var(--accent-text);
    background: var(--accent-soft);
    outline: none;
  }

  .info-tip.warn {
    border-color: var(--warn-text);
    background: var(--warn-soft);
    color: var(--warn-text);
    font: 800 10.5px/1 var(--font-sans);
  }

  .info-tip.warn:hover,
  .info-tip.warn:focus-visible {
    border-color: var(--warn-text);
    background: var(--warn-text);
    color: var(--panel);
  }

  .info-tip-pop {
    position: fixed;
    z-index: 9999;
    margin: 0;
    padding: 8px 11px;
    border: 1px solid color-mix(in srgb, var(--line-strong) 30%, transparent);
    border-radius: 9px;
    background: var(--ink);
    color: var(--panel);
    box-shadow: var(--shadow);
    font: 500 12.5px/1.55 var(--font-sans);
    font-style: normal;
    text-align: left;
    white-space: normal;
    word-break: break-word;
    pointer-events: none;
    animation: tip-fade 0.12s ease-out;
  }

  .info-tip-pop::after {
    content: '';
    position: absolute;
    left: var(--ax, 50%);
    bottom: -4.5px;
    width: 8px;
    height: 8px;
    background: inherit;
    border-right: 1px solid color-mix(in srgb, var(--line-strong) 30%, transparent);
    border-bottom: 1px solid color-mix(in srgb, var(--line-strong) 30%, transparent);
    transform: translateX(-50%) rotate(45deg);
  }

  .info-tip-pop.below::after {
    bottom: auto;
    top: -4.5px;
    border-right: none;
    border-bottom: none;
    border-left: 1px solid color-mix(in srgb, var(--line-strong) 30%, transparent);
    border-top: 1px solid color-mix(in srgb, var(--line-strong) 30%, transparent);
  }

  .info-tip-pop.warn {
    background: var(--warn-soft);
    color: var(--warn-text);
    border-color: color-mix(in srgb, var(--warn-text) 38%, transparent);
  }

  .info-tip-pop.warn::after {
    border-color: color-mix(in srgb, var(--warn-text) 38%, transparent);
  }

  @keyframes tip-fade {
    from {
      opacity: 0;
    }
    to {
      opacity: 1;
    }
  }
</style>
