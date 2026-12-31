<script lang="ts">
  import type { ThreadPostSort } from '$lib/api';
  import { countText, fullTime } from '$lib/utils/format';
  import type { OfflineSnapshotMeta } from './thread-helpers';

  interface Props {
    repliesEl?: HTMLElement;
    offlineSnapshot: OfflineSnapshotMeta | null;
    loading: boolean;
    hasThread: boolean;
    lzOnly: boolean;
    sort: ThreadPostSort;
    opDisplayReplyNum: number;
    onRefresh: () => void;
    onSelectLzOnly: (value: boolean) => void;
    onSelectSort: (value: ThreadPostSort) => void;
  }

  let {
    repliesEl = $bindable(),
    offlineSnapshot,
    loading,
    hasThread,
    lzOnly,
    sort,
    opDisplayReplyNum,
    onRefresh,
    onSelectLzOnly,
    onSelectSort,
  }: Props = $props();

  const sortOptions: Array<{ value: ThreadPostSort; label: string; testId: string }> = [
    { value: 'hot', label: '热门', testId: 'thread-sort-hot' },
    { value: 'asc', label: '正序', testId: 'thread-sort-asc' },
    { value: 'desc', label: '倒序', testId: 'thread-sort-desc' },
  ];
</script>

{#if offlineSnapshot}
  <div
    class="flex items-center justify-between gap-3 border-b border-line bg-sunken/80 px-4 py-1.5 text-xs text-ink-2 max-md:px-3.5"
    data-testid="offline-snapshot-banner"
  >
    <span class="min-w-0">
      当前展示本地存档快照（同步于 {fullTime(offlineSnapshot.last_synced_at)}）· 联网后点击刷新
    </span>
    <button
      type="button"
      class="btn btn-quiet min-h-7 shrink-0 px-2.5 text-xs text-accent-text pointer-coarse:min-h-9"
      disabled={loading}
      onclick={onRefresh}
    >
      刷新
    </button>
  </div>
{/if}

<div
  bind:this={repliesEl}
  class="sticky top-0 z-20 flex min-h-9 flex-nowrap items-center justify-between gap-2 border-b border-line bg-panel/95 px-4 py-1 backdrop-blur-md max-md:px-3.5"
>
  <div class="flex min-w-0 items-center gap-4" role="tablist" aria-label="回复筛选">
    <button
      type="button"
      role="tab"
      data-testid="thread-tab-all"
      aria-selected={!lzOnly}
      disabled={!hasThread}
      class="inline-flex shrink-0 items-center gap-1 py-1.5 text-[13.5px] leading-none whitespace-nowrap transition-colors disabled:pointer-events-none {lzOnly
        ? 'font-medium text-ink-3 hover:text-ink-2'
        : 'font-semibold text-ink'}"
      onclick={() => {
        if (lzOnly) onSelectLzOnly(false);
      }}
    >
      全部回复
      {#if opDisplayReplyNum > 0}
        <span class="text-[11px] font-normal text-ink-3 tabular-nums max-md:hidden">{countText(opDisplayReplyNum)}</span>
      {/if}
    </button>
    <button
      type="button"
      role="tab"
      data-testid="thread-tab-lz"
      aria-selected={lzOnly}
      disabled={!hasThread}
      class="inline-flex shrink-0 items-center gap-1 py-1.5 text-[13.5px] leading-none whitespace-nowrap transition-colors disabled:pointer-events-none {lzOnly
        ? 'font-semibold text-ink'
        : 'font-medium text-ink-3 hover:text-ink-2'}"
      onclick={() => {
        if (!lzOnly) onSelectLzOnly(true);
      }}
    >
      只看楼主
    </button>
  </div>
  <div
    class="inline-flex shrink-0 items-center rounded-full border border-line/60 bg-sunken/90 p-[2px]"
    role="radiogroup"
    aria-label="回复排序"
  >
    {#each sortOptions as opt (opt.value)}
      <button
        type="button"
        role="radio"
        data-testid={opt.testId}
        aria-checked={sort === opt.value}
        disabled={!hasThread}
        class="rounded-full px-2 py-1 text-[11px] leading-none whitespace-nowrap transition-colors disabled:pointer-events-none {sort === opt.value
          ? 'bg-panel font-semibold text-ink shadow-[0_1px_2px_rgb(0_0_0/.08)] dark:bg-raised'
          : 'font-medium text-ink-3 hover:text-ink-2'}"
        onclick={() => {
          if (sort !== opt.value) onSelectSort(opt.value);
        }}
      >
        {opt.label}
      </button>
    {/each}
  </div>
</div>
