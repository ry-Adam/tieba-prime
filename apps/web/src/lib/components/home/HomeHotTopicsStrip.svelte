<script lang="ts">
  import type { HotTopicItem } from '$lib/types';
  import { imageUrl } from '$lib/utils/links';
  import { isImageBroken, markImageBroken } from './HomeFeedCard.svelte';
  import { RANK_COLORS, formatHotStats } from './home-helpers';

  let {
    items,
    loading,
    loaded,
    error,
    onSelect,
    onRetry,
  }: {
    items: HotTopicItem[];
    loading: boolean;
    loaded: boolean;
    error: string | null;
    onSelect: (topic: HotTopicItem) => void;
    onRetry: () => void;
  } = $props();
</script>

<div class="mx-auto max-w-[820px] max-md:px-2" data-testid="home-hot-list">
  {#if items.length > 0}
    <ol class="overflow-hidden rounded-2xl bg-panel py-1 shadow-[0_1px_2px_rgb(20_32_56/0.04)] max-md:rounded-xl">
      {#each items as topic, i (i)}
        {const cover = $derived(imageUrl(topic.cover_url))}
        <li>
          <button
            type="button"
            class="flex w-full items-start gap-3 px-4 py-3 text-left transition-colors hover:bg-hover max-md:px-3"
            data-testid="hot-topic-item"
            onclick={() => onSelect(topic)}
          >
            <span
              class="w-7 shrink-0 text-center text-lg leading-6 font-bold tabular-nums italic {RANK_COLORS[topic.rank - 1] ??
                'text-ink-3'}">{topic.rank || i + 1}</span
            >
            <span class="min-w-0 flex-1">
              <span class="flex items-start justify-between gap-2">
                <span class="line-clamp-2 min-w-0 flex-1 text-[length:var(--read-font-size,13.5px)] leading-[1.45] font-semibold text-ink">
                  {topic.topic_name}
                </span>
                {#if topic.tag}
                  <span
                    class="mt-0.5 inline-flex shrink-0 items-center rounded-sm px-1.5 py-0.5 text-[10px] leading-none font-medium whitespace-nowrap {topic.tag.includes('新')
                      ? 'bg-accent-soft text-accent-text'
                      : 'bg-warn-soft text-warn-text'}">{topic.tag}</span
                  >
                {/if}
              </span>
              {#if topic.topic_desc}
                <span class="mt-0.5 line-clamp-2 text-xs text-ink-2">{topic.topic_desc}</span>
              {/if}
              <span class="mt-1 block text-[11px] leading-4 text-ink-3 tabular-nums">
                {formatHotStats(topic)}
              </span>
            </span>
            {#if cover && !isImageBroken(cover)}
              <img
                src={cover}
                alt=""
                loading="lazy"
                decoding="async"
                referrerpolicy="no-referrer"
                class="h-16 w-22 shrink-0 rounded-lg bg-sunken object-cover"
                onerror={() => markImageBroken(cover)}
              />
            {/if}
          </button>
        </li>
      {/each}
    </ol>
  {:else if loading || (!loaded && !error)}
    <div class="space-y-5 rounded-2xl bg-panel p-4 max-md:rounded-xl" role="status" aria-label="正在加载热点榜">
      {#each { length: 8 } as _, i (i)}
        <div class="flex gap-3">
          <div class="size-6 rounded-sm skeleton"></div>
          <div class="flex-1 space-y-2">
            <div class="h-4 w-1/2 rounded-sm skeleton"></div>
            <div class="h-3 w-4/5 rounded-sm skeleton"></div>
          </div>
        </div>
      {/each}
    </div>
  {:else}
    <div class="mx-auto my-10 flex max-w-[420px] flex-col items-center rounded-2xl bg-panel px-6 py-10 text-center">
      <h2 class="text-base font-semibold text-ink">{error ? '热点榜加载失败' : '暂无热点'}</h2>
      {#if error}<p class="mt-1.5 text-sm text-ink-3">{error}</p>{/if}
      <button type="button" class="btn mt-5" onclick={onRetry}>重试</button>
    </div>
  {/if}
</div>
