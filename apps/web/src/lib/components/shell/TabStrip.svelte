<script lang="ts">
  import ArrowLeft from 'lucide-svelte/icons/arrow-left';
  import { uniqueKey } from '$lib/utils/dedupe';
  import ArrowRight from 'lucide-svelte/icons/arrow-right';
  import Columns2 from 'lucide-svelte/icons/columns-2';
  import Copy from 'lucide-svelte/icons/copy-x';
  import LoaderCircle from 'lucide-svelte/icons/loader-circle';
  import Pin from 'lucide-svelte/icons/pin';
  import X from 'lucide-svelte/icons/x';
  import { ui } from '$lib/stores/ui.svelte';
  import { workspace, type Tab } from '$lib/stores/workspace.svelte';
  import { startReorder } from '$lib/utils/reorder';
  import { scrollFade } from '$lib/utils/scroll-fade';
  import { openContextMenu } from '../ui/Menu.svelte';
  import { tabIcon } from './tab-icon';

  let strip = $state<HTMLElement>();
  let dragged = $state<string | null>(null);

  // 右侧抽屉开合、切换标签或窗口变窄后当前标签可能被挤出可视区，要重新露出来
  $effect(() => {
    void [workspace.activeId, workspace.tabs.length, ui.drawerOpen && ui.dockDrawer, ui.width, ui.sidebarPinnedActive];
    strip?.querySelector(`[data-tab="${CSS.escape(workspace.activeId)}"]`)?.scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: 'smooth' });
  });

  function drag(event: PointerEvent, tab: Tab) {
    if (!strip || tab.kind === 'home' || event.pointerType === 'touch') return;
    startReorder(event, {
      container: strip,
      item: '[data-tab]',
      axis: 'x',
      index: workspace.tabs.findIndex((t) => t.id === tab.id),
      min: 1,
      onmove: (from, to) => workspace.moveTab(from, to),
      onactive: (on) => (dragged = on ? tab.id : null),
    });
  }

  const menu = (tab: Tab) => {
    const at = workspace.tabs.findIndex((t) => t.id === tab.id);
    return [
    { label: workspace.split ? '放到另一侧' : '在右侧分屏', icon: Columns2, run: () => workspace.sendToOtherSide(tab.id) },
    { label: '固定标签', icon: Pin, disabled: !tab.transient, run: () => workspace.pin(tab.id) },
    { label: '左移', icon: ArrowLeft, separated: true, disabled: at < 2, run: () => workspace.moveTab(at, at - 1) },
    { label: '右移', icon: ArrowRight, disabled: at < 1 || at >= workspace.tabs.length - 1, run: () => workspace.moveTab(at, at + 1) },
    { label: '关闭其他标签', icon: Copy, separated: true, run: () => workspace.closeOthers(tab.id) },
    { label: '关闭', icon: X, disabled: tab.kind === 'home', run: () => workspace.close(tab.id) },
    ];
  };
</script>

{#if workspace.tabs.length >= 2 || workspace.split}
<div class="flex h-[34px] shrink-0 items-center gap-1 border-b border-line bg-bg pr-2">
  <div bind:this={strip} role="tablist" aria-label="已打开的页面" class="no-bar flex h-full min-w-0 flex-1 items-center gap-0.5 overflow-x-auto px-2" {@attach scrollFade}>
    {#each workspace.tabs as tab, __i (uniqueKey(tab.id, __i))}
      {const side = $derived(workspace.sideOf(tab.id))}
      {const active = $derived(tab.id === workspace.activeId)}
      {const Icon = $derived(tabIcon(tab))}
      <div
        data-tab={tab.id}
        class="group relative flex h-6 max-w-52 shrink-0 items-center rounded-md text-xs transition-colors {tab.kind === 'home' ? '' : 'min-w-28'} {dragged ===
        tab.id
          ? 'z-10 cursor-grabbing opacity-80 shadow-pop'
          : ''} {active
          ? 'bg-panel text-ink shadow-[0_0_0_1px_var(--line)]'
          : side
            ? 'bg-hover text-ink'
            : 'text-ink-2 hover:bg-hover'}"
      >
        <button
          role="tab"
          aria-selected={active}
          class="flex h-full min-w-0 flex-1 items-center gap-1.5 rounded-md pl-2 {tab.kind === 'home' ? 'pr-2.5' : 'pr-6'}"
          title={tab.title}
          onpointerdown={(e) => drag(e, tab)}
          onclick={() => workspace.activate(tab.id)}
          ondblclick={() => workspace.pin(tab.id)}
          oncontextmenu={(e) => openContextMenu(e, menu(tab))}
          onauxclick={(e) => {
            if (e.button === 1) {
              const wasActive = tab.id === workspace.activeId;
              workspace.close(tab.id);
              if (wasActive) {
                requestAnimationFrame(() => {
                  const nextBtn = strip?.querySelector<HTMLElement>(
                    `[data-tab="${CSS.escape(workspace.activeId)}"] [role="tab"]`,
                  );
                  nextBtn?.focus();
                });
              }
            }
          }}
        >
          {#if tab.kind === 'web' && tab.loading}<LoaderCircle size={13} class="shrink-0 animate-spin text-ink-3" />
          {:else}<Icon size={13} class="shrink-0 {active ? 'text-accent-text' : 'text-ink-3'}" />{/if}
          <span class="truncate {tab.transient ? 'opacity-70' : ''}">{tab.title}</span>
        </button>
        {#if tab.kind !== 'home'}
          <button
            class="absolute right-0.5 flex size-4 items-center justify-center rounded-sm text-ink-3 opacity-0 group-hover:opacity-100 hover:bg-press hover:text-ink focus-visible:opacity-100 touch:opacity-100 {active
              ? 'opacity-100'
              : ''}"
            aria-label="关闭 {tab.title}"
            onclick={() => {
              const wasActive = tab.id === workspace.activeId;
              workspace.close(tab.id);
              if (wasActive) {
                requestAnimationFrame(() => {
                  const nextBtn = strip?.querySelector<HTMLElement>(
                    `[data-tab="${CSS.escape(workspace.activeId)}"] [role="tab"]`,
                  );
                  nextBtn?.focus();
                });
              }
            }}><X size={12} /></button
          >
        {/if}
      </div>
    {/each}
  </div>
</div>
{/if}
