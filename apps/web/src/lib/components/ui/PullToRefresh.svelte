<script lang="ts">
  import type { Snippet } from 'svelte';
  import ArrowDown from 'lucide-svelte/icons/arrow-down';
  import LoaderCircle from 'lucide-svelte/icons/loader-circle';
  import { PULL_REFRESH_EVENT, PULL_REFRESH_STATE_EVENT } from '$lib/utils/refresh';

  const THRESHOLD = 52;
  const MAX_PULL = 96;
  const REFRESH_HEIGHT = 40;

  let {
    onRefresh,
    disabled = false,
    class: className = '',
    scroller = $bindable<HTMLElement | undefined>(undefined),
    onscroll,
    children,
    ...rest
  }: {
    onRefresh: () => void | Promise<unknown>;
    disabled?: boolean;
    class?: string;
    scroller?: HTMLElement | undefined;
    onscroll?: (e: Event) => void;
    children: Snippet;
    [key: string]: unknown;
  } = $props();

  let pulling = $state(false);
  let pullDistance = $state(0);
  let refreshing = $state(false);
  let startY = 0;
  let startX = 0;

  const phase = $derived<'idle' | 'pulling' | 'ready' | 'refreshing'>(
    refreshing ? 'refreshing' : pullDistance >= THRESHOLD ? 'ready' : pullDistance > 4 ? 'pulling' : 'idle',
  );

  const indicatorHeight = $derived(
    refreshing ? REFRESH_HEIGHT : pullDistance > 4 ? Math.round(pullDistance) : 0,
  );

  async function triggerRefresh() {
    if (disabled || refreshing) return;
    refreshing = true;
    pullDistance = REFRESH_HEIGHT;
    window.dispatchEvent(new CustomEvent(PULL_REFRESH_STATE_EVENT, { detail: { refreshing: true } }));
    try {
      await onRefresh();
    } finally {
      refreshing = false;
      pullDistance = 0;
      window.dispatchEvent(new CustomEvent(PULL_REFRESH_STATE_EVENT, { detail: { refreshing: false } }));
    }
  }

  $effect(() => {
    const el = scroller;
    if (!el) return;

    const onTouchStart = (e: TouchEvent) => {
      if (disabled || refreshing || e.touches.length !== 1) {
        pulling = false;
        return;
      }
      if (el.scrollTop > 0) {
        pulling = false;
        return;
      }
      startY = e.touches[0].clientY;
      startX = e.touches[0].clientX;
      pulling = true;
    };

    const onTouchMove = (e: TouchEvent) => {
      if (!pulling || disabled || refreshing) return;
      if (e.touches.length !== 1) {
        pulling = false;
        pullDistance = 0;
        return;
      }
      if (el.scrollTop > 0) {
        pulling = false;
        pullDistance = 0;
        return;
      }
      const dy = e.touches[0].clientY - startY;
      const dx = Math.abs(e.touches[0].clientX - startX);
      if (dy <= 0 || (pullDistance === 0 && dx > dy)) {
        pulling = false;
        pullDistance = 0;
        return;
      }
      // 阻尼手感：前段跟手、后段渐紧
      const damped = Math.min(MAX_PULL, dy * 0.48);
      pullDistance = damped;
      if (damped > 4 && e.cancelable) {
        e.preventDefault();
      }
    };

    const onTouchEnd = () => {
      if (!pulling) return;
      pulling = false;
      if (pullDistance >= THRESHOLD) {
        void triggerRefresh();
      } else {
        pullDistance = 0;
      }
    };

    const onCustomPull = () => {
      void triggerRefresh();
    };

    el.addEventListener('touchstart', onTouchStart, { passive: true });
    el.addEventListener('touchmove', onTouchMove, { passive: false });
    el.addEventListener('touchend', onTouchEnd, { passive: true });
    el.addEventListener('touchcancel', onTouchEnd, { passive: true });
    el.addEventListener(PULL_REFRESH_EVENT, onCustomPull);
    return () => {
      el.removeEventListener('touchstart', onTouchStart);
      el.removeEventListener('touchmove', onTouchMove);
      el.removeEventListener('touchend', onTouchEnd);
      el.removeEventListener('touchcancel', onTouchEnd);
      el.removeEventListener(PULL_REFRESH_EVENT, onCustomPull);
    };
  });
</script>

<div
  bind:this={scroller}
  data-pull-refresh={phase}
  class={className}
  {onscroll}
  {...rest}
>
  <div
    class="pointer-events-none flex items-center justify-center overflow-hidden text-xs text-ink-3 select-none {pulling
      ? ''
      : 'transition-[height,opacity] duration-200 ease-out'}"
    style:height="{indicatorHeight}px"
    style:opacity={indicatorHeight > 0 ? 1 : 0}
    aria-hidden={indicatorHeight === 0}
  >
    <span class="inline-flex items-center gap-1.5 whitespace-nowrap">
      {#if phase === 'refreshing'}
        <LoaderCircle size={13} class="animate-spin text-accent-text" />
        <span>正在刷新…</span>
      {:else if phase === 'ready'}
        <ArrowDown size={13} class="rotate-180 text-accent-text transition-transform duration-150" />
        <span>松开立即刷新</span>
      {:else}
        <ArrowDown size={13} class="transition-transform duration-150" />
        <span>下拉刷新</span>
      {/if}
    </span>
  </div>
  {@render children()}
</div>
