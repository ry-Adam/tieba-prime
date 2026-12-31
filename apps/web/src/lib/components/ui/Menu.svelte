<script lang="ts" module>
  import type { MenuItem } from '$lib/stores/ui.svelte';

  export interface MenuOptions {
    /** 手机端底部操作面板顶部的单行预览标题（如「昵称：回复内容」） */
    header?: string;
  }

  let current = $state<{
    items: MenuItem[];
    x: number;
    y: number;
    alignRight: boolean;
    header?: string;
  } | null>(null);

  /** 从按钮展开 */
  export function openMenu(event: MouseEvent, items: MenuItem[], opts?: MenuOptions): void {
    event.stopPropagation();
    const rect = (event.currentTarget as HTMLElement).getBoundingClientRect();
    current = { items, x: rect.right, y: rect.bottom + 4, alignRight: true, header: opts?.header };
  }

  /** 在指定屏幕坐标展开（供长按等手势调用） */
  export function openMenuAt(x: number, y: number, items: MenuItem[], opts?: MenuOptions): void {
    current = { items, x, y, alignRight: false, header: opts?.header };
  }

  /** 右键展开；正在选字或点在链接上时让给系统菜单 */
  export function openContextMenu(event: MouseEvent, items: MenuItem[], opts?: MenuOptions): void {
    if (window.getSelection()?.toString() || (event.target as HTMLElement).closest('a, input, textarea')) return;
    event.preventDefault();
    current = { items, x: event.clientX, y: event.clientY, alignRight: false, header: opts?.header };
  }
</script>

<script lang="ts">
  import Check from 'lucide-svelte/icons/check';
  import { untrack } from 'svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import { hidePopoverSafe, showPopoverSafe, supportsPopover } from '$lib/utils/popover';
  import Avatar from './Avatar.svelte';

  const popoverOk = supportsPopover();

  let panel = $state<HTMLDivElement>();
  let pos = $state({ left: 0, top: 0 });
  let chosen = false;

  const isSheet = $derived(Boolean(current && ui.mobile));

  // 用 $effect 测量尺寸并定位，顺便抢焦点以便键盘操作；关时把焦点还给触发点
  $effect(() => {
    const state = current;
    if (!state || !panel) return;
    const opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    chosen = false;
    const el = panel;
    showPopoverSafe(el);
    if (!ui.mobile) {
      const { width, height } = el.getBoundingClientRect();
      const left = state.alignRight ? state.x - width : state.x;
      const top = state.y + height > window.innerHeight - 8 ? state.y - height - 8 : state.y;
      pos = {
        left: Math.max(8, Math.min(left, window.innerWidth - width - 8)),
        top: Math.max(8, Math.min(top, window.innerHeight - height - 8)),
      };
    }
    const releaseLayer = ui.mobile ? untrack(() => ui.pushLayer('context-menu', () => (current = null))) : null;
    el.focus({ preventScroll: true });
    return () => {
      releaseLayer?.();
      hidePopoverSafe(el);
      if (!chosen && opener?.isConnected) opener.focus({ preventScroll: true });
    };
  });

  function close() {
    current = null;
  }

  function runItem(item: MenuItem) {
    chosen = true;
    current = null;
    item.run();
  }

  function dismissOutside(event: PointerEvent) {
    if (current && !ui.mobile && !panel?.contains(event.target as Node)) current = null;
  }

  function onkeydown(event: KeyboardEvent) {
    if (event.key === 'Escape' || event.key === 'Tab') {
      event.preventDefault();
      event.stopPropagation();
      current = null;
      return;
    }
    const step = event.key === 'ArrowDown' ? 1 : event.key === 'ArrowUp' ? -1 : 0;
    if (!step || !panel) return;
    event.preventDefault();
    const buttons = [...panel.querySelectorAll<HTMLElement>('button:not(:disabled)')];
    const at = buttons.indexOf(document.activeElement as HTMLElement);
    buttons[(at + step + buttons.length) % buttons.length]?.focus();
  }
</script>

<svelte:window onpointerdowncapture={dismissOutside} onblur={() => (current = null)} onresize={() => (current = null)} />

{#if current}
  {#if isSheet}
    <div
      bind:this={panel}
      popover={popoverOk ? 'manual' : undefined}
      role="menu"
      tabindex="-1"
      data-testid="menu-bottom-sheet"
      class="fixed inset-0 z-[9999] m-0 flex h-full w-full max-w-none flex-col justify-end border-0 bg-transparent p-0 text-ink outline-none"
      {onkeydown}
    >
      <button
        type="button"
        aria-label="关闭菜单"
        tabindex="-1"
        class="fixed inset-0 m-0 border-0 bg-black/40 p-0"
        onpointerdown={(e) => {
          e.stopPropagation();
          close();
        }}
        onclick={(e) => {
          e.stopPropagation();
          close();
        }}
      ></button>
      <div
        class="relative max-h-[78dvh] w-full overflow-y-auto overscroll-contain rounded-t-2xl border-t border-line bg-raised pb-[max(8px,env(safe-area-inset-bottom))] shadow-pop"
      >
        {#if current.header}
          <div
            data-testid="menu-sheet-header"
            class="truncate border-b border-line/70 px-4 py-3 text-center text-xs text-ink-3"
          >
            {current.header}
          </div>
        {/if}

        <div class="py-1">
          {#each current.items as item, i (i)}
            {#if item.separated}<div class="mx-4 my-1 h-px bg-line/80"></div>{/if}
            <button
              type="button"
              role="menuitem"
              disabled={item.disabled}
              class="flex min-h-12 w-full items-center gap-3 px-4 py-2.5 text-left text-[15px] outline-none active:bg-hover disabled:cursor-not-allowed disabled:opacity-60 {item.danger
                ? 'text-danger-text'
                : 'text-ink'}"
              onclick={() => runItem(item)}
            >
              {#if item.avatar}<Avatar src={item.avatar.src} name={item.avatar.name} size={22} square />
              {:else if item.icon}<item.icon size={17} class="shrink-0 opacity-75" />{/if}
              <span class="min-w-0 flex-1 truncate">{item.label}</span>
              {#if item.hint}<span class="shrink-0 text-xs text-ink-3">{item.hint}</span>{/if}
              {#if item.checked}<Check size={16} class="shrink-0 text-accent-text" />{/if}
            </button>
          {/each}
        </div>

        <div class="h-2 border-y border-line/50 bg-sunken/80" aria-hidden="true"></div>
        <button
          type="button"
          data-testid="menu-sheet-cancel"
          class="flex min-h-12 w-full items-center justify-center px-4 text-[15px] font-medium text-ink active:bg-hover"
          onclick={close}
        >
          取消
        </button>
      </div>
    </div>
  {:else}
    <div
      bind:this={panel}
      popover={popoverOk ? 'manual' : undefined}
      role="menu"
      tabindex="-1"
      class="fixed z-[9999] m-0 max-h-[70dvh] min-w-44 max-w-64 overflow-y-auto rounded-xl border border-line bg-raised p-1 text-ink shadow-pop"
      style:left="{pos.left}px"
      style:top="{pos.top}px"
      style:right="auto"
      style:bottom="auto"
      {onkeydown}
    >
      {#each current.items as item, i (i)}
        {#if item.separated}<div class="mx-2 my-1 h-px bg-line"></div>{/if}
        <button
          type="button"
          role="menuitem"
          disabled={item.disabled}
          class="flex w-full items-center gap-2.5 rounded-lg px-2.5 py-1.5 text-left text-sm outline-none hover:bg-hover focus-visible:bg-hover disabled:cursor-not-allowed disabled:opacity-60 pointer-coarse:py-2.5
            {item.danger ? 'text-danger-text' : ''}"
          onclick={() => runItem(item)}
        >
          {#if item.avatar}<Avatar src={item.avatar.src} name={item.avatar.name} size={22} square />
          {:else if item.icon}<item.icon size={15} class="shrink-0 opacity-75" />{/if}
          <span class="min-w-0 flex-1 truncate">{item.label}</span>
          {#if item.hint}<span class="shrink-0 text-xs text-ink-3">{item.hint}</span>{/if}
          {#if item.checked}<Check size={15} class="shrink-0 text-accent-text" />{/if}
        </button>
      {/each}
    </div>
  {/if}
{/if}
