<script lang="ts">
  import Archive from 'lucide-svelte/icons/archive';
  import { uniqueKey } from '$lib/utils/dedupe';
  import RefreshCw from 'lucide-svelte/icons/refresh-cw';
  import Search from 'lucide-svelte/icons/search';
  import { api, errorText } from '$lib/api';
  import State from '$lib/components/ui/State.svelte';
  import { progress } from '$lib/stores/progress.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import { workspace } from '$lib/stores/workspace.svelte';
  import type { ArchivedThreadSummary } from '$lib/types';
  import { forumTitle, fullTime } from '$lib/utils/format';

  let { onnavigate }: { onnavigate?: () => void } = $props();

  let items = $state<ArchivedThreadSummary[]>([]);
  let query = $state('');
  let loading = $state(true);
  let syncingTid = $state<number | null>(null);
  let seq = 0;

  async function load(q = query) {
    const mine = ++seq;
    loading = true;
    try {
      const list = await api.listArchivedThreads({
        q: q.trim() || undefined,
        limit: 100,
      });
      if (mine === seq) items = list;
    } catch (e) {
      if (mine === seq) ui.toast(errorText(e), 'danger');
    } finally {
      if (mine === seq) loading = false;
    }
  }

  $effect(() => {
    const q = query;
    const timer = setTimeout(() => {
      void load(q);
    }, 180);
    return () => clearTimeout(timer);
  });

  function openArchived(item: ArchivedThreadSummary) {
    onnavigate?.();
    workspace.openThread({ tid: item.tid, fid: item.fid, title: item.title });
  }

  async function syncOne(item: ArchivedThreadSummary) {
    if (syncingTid !== null) return;
    syncingTid = item.tid;
    try {
      const res = await api.syncArchivedThread(item.tid, {
        max_pages: 5,
        include_comments: true,
      });
      if (res.added_posts > 0) {
        ui.toast(`新增 ${res.added_posts} 楼`, 'success');
      } else {
        ui.toast('本地存档已是最新，无新增楼层', 'info');
      }
      if (res.warnings.length) {
        ui.toast(res.warnings[0], 'info');
      }
      await load(query);
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      syncingTid = null;
    }
  }
</script>

<div class="flex flex-col gap-3">
  <div class="relative flex items-center">
    <Search size={14} class="pointer-events-none absolute left-3 text-ink-3" />
    <input
      type="search"
      class="field h-9 w-full pl-8 text-sm"
      placeholder="筛选本地已存档的帖子标题或吧名…"
      bind:value={query}
    />
  </div>

  {#if loading && !items.length}
    <State compact loading text="正在加载本地存档…" />
  {:else if !items.length}
    <p class="rounded-lg border border-dashed border-line py-10 text-center text-xs text-ink-3">
      {query.trim() ? '暂无相关存档' : '暂无离线存档'}
    </p>
  {:else}
    <ul class="card max-h-96 divide-y divide-line overflow-y-auto">
      {#each items as item, __i (uniqueKey(item.tid, __i))}
        {const live = $derived(progress.archiveSync[item.tid])}
        <li class="flex items-center gap-2 px-3 py-2.5">
          <Archive size={14} class="shrink-0 text-ink-3" />
          <button type="button" class="min-w-0 flex-1 text-left" onclick={() => openArchived(item)}>
            <span class="block truncate text-sm font-medium text-ink">{item.title || '（无标题）'}</span>
            <span class="block text-xs text-ink-3 tabular-nums">
              {forumTitle(item.fname)} · 已存至 {item.last_synced_floor} 楼 ·
              <span class="whitespace-nowrap">同步于 {fullTime(item.last_synced_at)}</span>
            </span>
            {#if live && !live.done}
              <span class="mt-0.5 block text-[11px] text-accent-text tabular-nums">
                正在同步第 {live.page} 页（已新增 {live.added_posts} 楼）…
              </span>
            {/if}
          </button>
          <button
            type="button"
            class="btn min-h-8 shrink-0 gap-1 px-2.5 text-xs pointer-coarse:min-h-10"
            disabled={syncingTid !== null}
            onclick={() => void syncOne(item)}
          >
            <RefreshCw size={12} class={syncingTid === item.tid ? 'animate-spin' : ''} />
            {syncingTid === item.tid ? '同步中…' : '增量同步'}
          </button>
        </li>
      {/each}
    </ul>
  {/if}
</div>
