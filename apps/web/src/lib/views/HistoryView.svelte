<script lang="ts">
  import { untrack } from 'svelte';
  import { uniqueKey } from '$lib/utils/dedupe';
  import History from 'lucide-svelte/icons/history';
  import Search from 'lucide-svelte/icons/search';
  import Trash2 from 'lucide-svelte/icons/trash-2';
  import X from 'lucide-svelte/icons/x';
  import { api, errorText } from '$lib/api';
  import State from '$lib/components/ui/State.svelte';
  import PullToRefresh from '$lib/components/ui/PullToRefresh.svelte';
  import { browse } from '$lib/stores/browse.svelte';
  import { swrCache } from '$lib/stores/swr-cache';
  import { ui } from '$lib/stores/ui.svelte';
  import { workspace } from '$lib/stores/workspace.svelte';
  import type { ReadHistoryItem } from '$lib/types';
  import { forumTitle, timeAgo, toDate } from '$lib/utils/format';

  interface HistoryGroup {
    id: 'today' | 'yesterday' | 'earlier';
    label: string;
    items: ReadHistoryItem[];
  }

  const FLOORS_PER_PAGE = 30;

  let items = $state<ReadHistoryItem[]>(swrCache.getHistory() ?? []);
  let query = $state('');
  let loading = $state(untrack(() => items.length === 0));
  let clearing = $state(false);
  let error = $state<string | null>(null);
  let seq = 0;

  const filteredItems = $derived.by(() => {
    const keyword = query.trim().toLowerCase();
    if (!keyword) return items;
    return items.filter(
      (item) =>
        item.title.toLowerCase().includes(keyword) ||
        item.fname.toLowerCase().includes(keyword) ||
        item.author_name.toLowerCase().includes(keyword),
    );
  });

  const groups = $derived.by<HistoryGroup[]>(() => {
    const now = new Date();
    const todayStart = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
    const yesterdayStart = new Date(now.getFullYear(), now.getMonth(), now.getDate() - 1).getTime();

    const today: ReadHistoryItem[] = [];
    const yesterday: ReadHistoryItem[] = [];
    const earlier: ReadHistoryItem[] = [];

    for (const item of filteredItems) {
      const ts = toDate(item.viewed_at)?.getTime() ?? 0;
      if (ts >= todayStart) today.push(item);
      else if (ts >= yesterdayStart) yesterday.push(item);
      else earlier.push(item);
    }

    const result: HistoryGroup[] = [];
    if (today.length) result.push({ id: 'today', label: '今天', items: today });
    if (yesterday.length) result.push({ id: 'yesterday', label: '昨天', items: yesterday });
    if (earlier.length) result.push({ id: 'earlier', label: '更早', items: earlier });
    return result;
  });

  function progressText(item: ReadHistoryItem): string {
    if (item.last_page > 1 && item.last_floor > 1) {
      return `第 ${item.last_page} 页 · 第 ${item.last_floor} 楼`;
    }
    if (item.last_floor > 1) return `第 ${item.last_floor} 楼`;
    if (item.last_page > 1) return `第 ${item.last_page} 页`;
    return '';
  }

  async function loadHistory(initial = false) {
    const mine = ++seq;
    if (initial && !items.length) loading = true;
    error = null;
    try {
      const scope = swrCache.scope;
      const list = await api.readHistory(200);
      if (mine !== seq || swrCache.scope !== scope) return;
      items = list;
      swrCache.setHistory(list, scope);
    } catch (e) {
      if (mine !== seq) return;
      error = errorText(e) || '浏览历史加载失败';
    } finally {
      if (mine === seq) {
        loading = false;
      }
    }
  }

  async function clearAll() {
    if (!items.length || clearing) return;
    const { ok } = await ui.ask({
      title: '清空浏览历史？',
      body: '将清除本机保存的全部浏览记录，清空后无法恢复。',
      okLabel: '清空记录',
      danger: true,
    });
    if (!ok) return;
    clearing = true;
    try {
      await api.clearReadHistory();
      browse.clearRecent();
      items = [];
      swrCache.clearHistory();
      ui.toast('浏览历史已清空', 'success');
    } catch (e) {
      const msg = errorText(e);
      if (msg) ui.toast(msg, 'danger');
    } finally {
      clearing = false;
    }
  }

  function openItem(item: ReadHistoryItem) {
    const floor =
      item.last_floor > 1
        ? item.last_floor
        : item.last_page > 1
          ? (item.last_page - 1) * FLOORS_PER_PAGE + 1
          : undefined;
    swrCache.seedThreadPreview({
      tid: item.tid,
      fid: item.fid || undefined,
      fname: item.fname || undefined,
      title: item.title || undefined,
      author_name: item.author_name || undefined,
    });
    workspace.openThread({
      tid: item.tid,
      fid: item.fid || undefined,
      floor,
      title: item.title || undefined,
    });
  }

  // 页面打开过就一直挂着，每次切回来都要重新取一遍，刚看过的帖子才会出现
  let entered = false;
  $effect(() => {
    if (workspace.activeId !== 'page:history') return;
    untrack(() => {
      void loadHistory(!entered);
      entered = true;
    });
  });
</script>

<PullToRefresh class="scroll-y h-full bg-bg" onRefresh={() => loadHistory(false)}>
  <div class="mx-auto max-w-[720px] space-y-5 px-5 pt-5 pb-[calc(32px+env(safe-area-inset-bottom))] max-md:px-4 max-md:pt-4">
    <header class="flex flex-wrap items-start justify-between gap-3 px-1">
      <div class="min-w-0">
        <h1 class="text-lg font-semibold text-ink">浏览历史</h1>
        {#if items.length}<p class="mt-0.5 text-xs text-ink-3 tabular-nums">最近 {items.length} 条</p>{/if}
      </div>
      <div class="flex shrink-0 items-center gap-2">
        {#if items.length}
          <button
            type="button"
            class="btn btn-quiet h-8 px-2.5 text-xs text-danger-text hover:bg-danger-soft/70"
            disabled={clearing}
            onclick={() => void clearAll()}
          >
            <Trash2 size={14} />
            <span>{clearing ? '清空中…' : '清空记录'}</span>
          </button>
        {/if}
      </div>
    </header>

    <div class="rounded-2xl border border-line bg-panel p-3">
      <div class="relative">
        <Search size={15} class="pointer-events-none absolute top-1/2 left-3 -translate-y-1/2 text-ink-3" />
        <input
          type="search"
          class="field h-9 pr-8 pl-9"
          bind:value={query}
          placeholder="搜索标题、贴吧或作者…"
          aria-label="搜索浏览历史"
        />
        {#if query}
          <button
            type="button"
            class="absolute top-1/2 right-1.5 flex size-6 -translate-y-1/2 items-center justify-center rounded-md text-ink-3 transition-colors hover:bg-hover hover:text-ink"
            aria-label="清空搜索词"
            onclick={() => (query = '')}
          >
            <X size={14} />
          </button>
        {/if}
      </div>
    </div>

    {#if loading}
      <div class="space-y-4" aria-busy="true" aria-label="正在加载浏览历史">
        <div class="space-y-2">
          <span class="ml-1 block h-3.5 w-12 animate-pulse rounded-sm bg-sunken"></span>
          <div class="divide-y divide-line overflow-hidden rounded-2xl border border-line bg-panel">
            {#each [0, 1, 2, 3, 4] as row (row)}
              <div class="space-y-2.5 px-4 py-3.5">
                <span class="block h-4 w-4/5 animate-pulse rounded-sm bg-sunken"></span>
                <div class="flex items-center gap-2">
                  <span class="h-4 w-16 animate-pulse rounded-full bg-sunken"></span>
                  <span class="h-3.5 w-24 animate-pulse rounded-sm bg-sunken/80"></span>
                  <span class="ml-auto h-3.5 w-14 animate-pulse rounded-sm bg-sunken/70"></span>
                </div>
              </div>
            {/each}
          </div>
        </div>
      </div>
    {:else if error && !items.length}
      <div class="rounded-2xl border border-line bg-panel">
        <State
          icon={History}
          title="浏览历史加载失败"
          text={error}
          retry={() => void loadHistory(true)}
        />
      </div>
    {:else if groups.length}
      {#each groups as group, __i (uniqueKey(group.id, __i))}
        <section>
          <div class="mb-2 flex flex-wrap items-center justify-between gap-2 px-1">
            <h2 class="text-xs font-medium tracking-wide text-ink-3">{group.label}</h2>
            <span class="text-xs text-ink-3 tabular-nums">{group.items.length} 条</span>
          </div>
          <ul class="divide-y divide-line overflow-hidden rounded-2xl border border-line bg-panel">
            {#each group.items as item, __i (uniqueKey(item.tid, __i))}
              {const progress = $derived(progressText(item))}
              <li>
                <button
                  type="button"
                  class="flex w-full flex-col gap-1.5 px-4 py-3.5 text-left transition-colors hover:bg-hover active:bg-press"
                  onclick={() => openItem(item)}
                >
                  <span class="line-clamp-2 text-[15px] leading-snug font-medium text-ink">
                    {item.title || '（无标题）'}
                  </span>
                  <div class="flex flex-wrap items-center gap-x-2 gap-y-1 text-xs text-ink-3">
                    {#if item.fname}
                      <span class="inline-flex max-w-36 items-center truncate rounded-full bg-sunken px-2 py-0.5 text-[11px] font-medium text-ink-2">
                        {forumTitle(item.fname)}
                      </span>
                    {/if}
                    {#if item.author_name}
                      <span class="max-w-32 truncate">{item.author_name}</span>
                    {/if}
                    {#if progress}
                      <span class="font-medium text-accent-text">{progress}</span>
                    {/if}
                    {#if timeAgo(item.viewed_at)}
                      <time class="ml-auto shrink-0 tabular-nums">{timeAgo(item.viewed_at)}</time>
                    {/if}
                  </div>
                </button>
              </li>
            {/each}
          </ul>
        </section>
      {/each}
    {:else if query.trim()}
      <div class="rounded-2xl border border-line bg-panel">
        <State
          icon={Search}
          title="暂无相关记录"
        >
          <button type="button" class="btn" onclick={() => (query = '')}>清空搜索</button>
        </State>
      </div>
    {:else}
      <div class="rounded-2xl border border-line bg-panel">
        <State
          icon={History}
          title="暂无浏览历史"
        />
      </div>
    {/if}
  </div>
</PullToRefresh>
