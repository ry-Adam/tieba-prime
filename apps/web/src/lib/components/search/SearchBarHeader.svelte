<script lang="ts">
  import ArrowLeft from 'lucide-svelte/icons/arrow-left';
  import ArrowUpRight from 'lucide-svelte/icons/arrow-up-right';
  import Link2 from 'lucide-svelte/icons/link-2';
  import Search from 'lucide-svelte/icons/search';
  import X from 'lucide-svelte/icons/x';
  import { openTiebaLink } from '$lib/stores/deeplink.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import { workspace } from '$lib/stores/workspace.svelte';
  import { countText, forumTitle } from '$lib/utils/format';
  import { isImeComposing } from '$lib/utils/keyboard';
  import { describeParsedTiebaTarget, parseTiebaLink } from '$lib/utils/tieba-link';
  import { SEARCH_TABS, type SearchTab } from './search-helpers';

  interface Props {
    inputEl?: HTMLInputElement | null;
    word: string;
    scope: { fid?: number; fname: string } | null;
    searched: boolean;
    activeTab: SearchTab;
    forumsCount: number | null;
    postsCount: number | null;
    usersCount: number | null;
    onSubmit: (event: Event) => void;
    onClearInput: () => void;
    onClearScope: () => void;
    onSelectTab: (tab: SearchTab) => void;
  }

  let {
    inputEl = $bindable(null),
    word = $bindable(''),
    scope,
    searched,
    activeTab,
    forumsCount,
    postsCount,
    usersCount,
    onSubmit,
    onClearInput,
    onClearScope,
    onSelectTab,
  }: Props = $props();

  const smartTarget = $derived.by(() => {
    const trimmed = word.trim();
    if (!trimmed) return null;
    return parseTiebaLink(trimmed);
  });
  const smartDesc = $derived(smartTarget ? describeParsedTiebaTarget(smartTarget) : null);

  function openSmartTarget() {
    const trimmed = word.trim();
    if (!trimmed) return;
    void openTiebaLink(trimmed, { source: 'search-smart-paste' });
  }
</script>

<!-- 顶部纯净搜索栏 -->
<div class="flex items-center gap-2">
  <!-- 手机端顶栏已有返回键，这里只给桌面端 -->
  {#if !ui.mobile}
    <button
      type="button"
      class="btn btn-quiet btn-icon size-9 shrink-0"
      aria-label="返回"
      onclick={() => workspace.back()}
    >
      <ArrowLeft size={17} />
    </button>
  {/if}
  <form
    onsubmit={onSubmit}
    class="flex min-h-10 min-w-0 flex-1 items-center gap-2 rounded-full border border-line bg-sunken/70 pr-1 pl-3.5 transition-colors focus-within:border-accent focus-within:bg-panel max-md:min-h-11 pointer-coarse:min-h-11"
  >
    <Search size={16} class="shrink-0 text-ink-3" />
    <input
      bind:this={inputEl}
      type="search"
      bind:value={word}
      placeholder={scope
        ? `搜索${forumTitle(scope.fname)}内的帖子…`
        : activeTab === 'forums'
          ? '搜索贴吧名称…'
          : ui.mobile
            ? '搜贴子、贴吧或用户…'
            : '搜贴子、贴吧、昵称、用户名或贴吧ID'}
      aria-label="搜索关键词"
      class="min-w-0 flex-1 bg-transparent text-sm text-ink outline-none placeholder:text-ink-3 max-md:min-h-9 max-md:text-base pointer-coarse:min-h-9 pointer-coarse:text-base [&::-webkit-search-cancel-button]:hidden"
      onkeydown={(e) => {
        if (e.key === 'Enter' && isImeComposing(e)) e.preventDefault();
      }}
    />
    {#if word}
      <button
        type="button"
        class="inline-flex size-6 shrink-0 items-center justify-center rounded-full bg-ink/10 text-ink-2 transition-colors hover:bg-ink/20 hover:text-ink max-md:size-9 pointer-coarse:size-9"
        aria-label="清空关键词"
        onclick={onClearInput}
      >
        <X size={13} />
      </button>
    {/if}
    <button
      type="submit"
      class="btn btn-primary h-8 shrink-0 rounded-full px-4 text-[13px] font-medium whitespace-nowrap max-md:min-h-9 pointer-coarse:min-h-9"
    >
      搜索
    </button>
  </form>
</div>

<!-- 贴吧链接 / 口令 / 分享文案智能识别直达条 -->
{#if smartTarget && smartDesc}
  <div class="mt-2.5 pl-11 max-md:pl-0">
    <button
      type="button"
      class="flex w-full items-center gap-2.5 rounded-xl border border-accent/25 bg-accent-soft/80 px-3 py-2 text-left text-xs text-accent-text transition-colors hover:bg-accent-soft"
      data-testid="search-smart-link-pill"
      onclick={openSmartTarget}
    >
      <Link2 size={14} class="shrink-0" />
      <span class="min-w-0 flex-1 truncate font-medium">{smartDesc.label}</span>
      <span class="inline-flex shrink-0 items-center gap-0.5 font-semibold whitespace-nowrap">
        {smartDesc.action}
        <ArrowUpRight size={13} />
      </span>
    </button>
  </div>
{/if}

<!-- 当前吧内搜索范围胶囊 -->
{#if scope}
  <div class="mt-2.5 flex items-center gap-2 pl-11 max-md:pl-0">
    <span
      class="inline-flex items-center gap-1.5 rounded-full bg-accent-soft px-2.5 py-1 text-xs font-medium text-accent-text"
      data-testid="search-scope-chip"
    >
      <span>当前范围：{forumTitle(scope.fname)}</span>
      <button
        type="button"
        class="inline-flex items-center gap-0.5 rounded-full px-1 py-0.5 text-[11px] transition-colors hover:bg-accent/15"
        aria-label="取消贴吧范围限定，切换为全站搜索"
        onclick={onClearScope}
      >
        <X size={11} />
        <span>切回全站</span>
      </button>
    </span>
  </div>
{/if}

<!-- 4 大清爽分栏 -->
{#if searched}
  <div
    class="mt-3 flex items-center gap-1 border-b border-line"
    role="tablist"
    aria-label="搜索结果分类"
  >
    {#each SEARCH_TABS as tab (tab.id)}
      {const selected = $derived(activeTab === tab.id)}
      {const count = $derived(
        tab.id === 'forums' ? forumsCount : tab.id === 'posts' ? postsCount : tab.id === 'users' ? usersCount : null,
      )}
      <button
        type="button"
        role="tab"
        aria-selected={selected}
        data-testid={`search-tab-${tab.id}`}
        class="relative flex items-center gap-1 px-4 py-2.5 text-[14px] whitespace-nowrap transition-colors {selected
          ? 'font-semibold text-accent-text'
          : 'font-medium text-ink-2 hover:text-ink'}"
        onclick={() => onSelectTab(tab.id)}
      >
        <span>{tab.label}</span>
        {#if count !== null}
          <span class="text-[11px] text-ink-3 tabular-nums">{countText(count)}</span>
        {/if}
        {#if selected}
          <span class="absolute right-3 bottom-0 left-3 h-[2.5px] rounded-full bg-accent"></span>
        {/if}
      </button>
    {/each}
  </div>
{/if}
