<script lang="ts">
  import Compass from 'lucide-svelte/icons/compass';
  import { ui } from '$lib/stores/ui.svelte';
  import type { HomeTab } from '$lib/stores/workspace.svelte';

  let {
    activeTab,
    onSelectTab,
  }: {
    activeTab: HomeTab;
    onSelectTab: (tab: HomeTab) => void;
  } = $props();
</script>

{#snippet homeTabButton(tab: HomeTab, label: string)}
  <button
    type="button"
    role="tab"
    aria-selected={activeTab === tab}
    data-testid="home-tab-{tab}"
    class="relative h-11 px-3 text-base transition-colors {activeTab === tab
      ? 'font-semibold text-ink'
      : 'font-medium text-ink-3 hover:text-ink'}"
    onclick={() => onSelectTab(tab)}
  >
    {label}
    {#if activeTab === tab}<span class="absolute bottom-1 left-1/2 h-[3px] w-5 -translate-x-1/2 rounded-full bg-accent"></span>{/if}
  </button>
{/snippet}

<!-- 顶部栏：「推荐 | 热点」双标签；桌面端没有底栏，「进吧」入口留在右侧 -->
<div
  class="mx-auto flex items-center justify-between gap-2 {ui.mobile
    ? 'sticky top-0 z-10 mb-2 border-b border-line bg-panel/95 px-2 backdrop-blur-sm'
    : 'mb-1'} {activeTab === 'forums' ? '' : 'max-w-[820px]'}"
>
  <div class="flex items-center" role="tablist" aria-label="首页视图">
    {@render homeTabButton('recommend', '推荐')}
    {@render homeTabButton('hot', '热点')}
  </div>

  {#if !ui.mobile}
    <div class="flex items-center gap-1">
      <button
        type="button"
        class="btn btn-quiet h-8 gap-1 rounded-full px-2.5 text-xs {activeTab === 'forums'
          ? 'bg-accent-soft text-accent-text'
          : ''}"
        data-testid="home-tab-forums"
        aria-pressed={activeTab === 'forums'}
        onclick={() => onSelectTab('forums')}
      >
        <Compass size={13} />进吧
      </button>
    </div>
  {/if}
</div>
