<script lang="ts">
  import Compass from 'lucide-svelte/icons/compass';
  import LoaderCircle from 'lucide-svelte/icons/loader-circle';
  import LogIn from 'lucide-svelte/icons/log-in';
  import Search from 'lucide-svelte/icons/search';
  import { ui } from '$lib/stores/ui.svelte';
  import type { PersonalizedFeedItem } from '$lib/types';
  import { uniqueKey } from '$lib/utils/dedupe';
  import HomeFeedCard from './HomeFeedCard.svelte';

  let {
    items,
    loading,
    loadingMore,
    loaded,
    hasMore,
    error,
    hasAccount,
    hasPendingFresh,
    lastSeenBoundaryTid,
    bottomSentinel = $bindable<HTMLElement | undefined>(),
    onApplyPendingFresh,
    onRefresh,
    onLoadMore,
    onHideItem,
    onGoToForumsHub,
    onOpenForum,
    onOpenThread,
    onPrefetchThread,
  }: {
    items: PersonalizedFeedItem[];
    loading: boolean;
    loadingMore: boolean;
    loaded: boolean;
    hasMore: boolean;
    error: string | null;
    hasAccount: boolean;
    hasPendingFresh: boolean;
    lastSeenBoundaryTid: number | null;
    bottomSentinel?: HTMLElement;
    onApplyPendingFresh: () => void;
    onRefresh: () => void;
    onLoadMore: () => void;
    onHideItem: (item: PersonalizedFeedItem) => void;
    onGoToForumsHub: () => void;
    onOpenForum: (item: PersonalizedFeedItem) => void;
    onOpenThread: (item: PersonalizedFeedItem, focusReplies?: boolean) => void;
    onPrefetchThread: (item: PersonalizedFeedItem) => void;
  } = $props();
</script>

<div class="relative mx-auto max-w-[820px] max-md:px-2" data-testid="home-recommend-feed">
  {#if hasPendingFresh}
    <div class="sticky top-2 z-20 flex justify-center pb-2 max-md:top-12">
      <button
        type="button"
        class="inline-flex items-center gap-1.5 rounded-full bg-accent px-4 py-1.5 text-xs font-medium text-white shadow-md transition-transform hover:opacity-95 active:scale-95"
        data-testid="home-fresh-feed-pill"
        onclick={onApplyPendingFresh}
      >
        <span>有新推荐 · 点击查看</span>
      </button>
    </div>
  {/if}
  {#if loading && items.length === 0}
    <div class="space-y-2.5 max-md:space-y-2">
      {#each { length: 5 } as _, i (i)}
        <div class="animate-pulse rounded-2xl bg-panel p-4 max-md:rounded-xl">
          <div class="flex items-center gap-2.5">
            <div class="size-9 rounded-lg bg-sunken"></div>
            <div class="space-y-1.5">
              <div class="h-3.5 w-24 rounded-sm bg-sunken"></div>
              <div class="h-3 w-32 rounded-sm bg-sunken"></div>
            </div>
          </div>
          <div class="mt-3 h-5 w-3/4 rounded-sm bg-sunken"></div>
          <div class="mt-2 h-4 w-full rounded-sm bg-sunken"></div>
          <div class="mt-1.5 h-4 w-2/3 rounded-sm bg-sunken"></div>
        </div>
      {/each}
    </div>
  {:else if !hasAccount && items.length === 0 && loaded}
    <div
      class="card mx-auto my-8 flex max-w-[460px] flex-col items-center px-7 py-10 text-center max-md:mx-3"
      data-testid="home-onboarding-card"
    >
      <h2 class="text-lg font-semibold text-ink">清爽逛贴吧</h2>
      <p class="mt-2 max-w-[340px] text-sm leading-relaxed text-balance text-ink-2">
        零广告、零直播打扰。登录后即可获得个性化推荐、关注贴吧与一键极速签到。
      </p>
      <div class="mt-6 flex flex-wrap justify-center gap-2.5">
        <button
          type="button"
          class="btn btn-primary"
          data-testid="home-login-btn"
          onclick={() => ui.openLogin()}
        >
          <LogIn size={15} />立即登录
        </button>
        <button type="button" class="btn" onclick={() => (ui.paletteOpen = true)}>
          <Search size={15} />搜索贴吧
        </button>
      </div>
    </div>
  {:else if items.length === 0}
    <div class="mx-auto my-10 flex max-w-[420px] flex-col items-center rounded-2xl border border-line bg-panel px-6 py-10 text-center max-md:mx-3">
      <Compass size={28} class="mb-3 text-ink-3" />
      <h2 class="text-base font-semibold text-ink">
        {error ? '推荐加载失败' : '暂无新内容'}
      </h2>
      {#if error}<p class="mt-1.5 text-sm leading-relaxed text-ink-3">{error}</p>{/if}
      <div class="mt-5 flex flex-wrap justify-center gap-2">
        <button type="button" class="btn" onclick={onRefresh}>
          重试
        </button>
        <button type="button" class="btn btn-primary" onclick={onGoToForumsHub}>
          <Compass size={14} />进吧
        </button>
      </div>
    </div>
  {:else}
    <div class="space-y-2.5 max-md:space-y-2">
      {#each items as item, __i (uniqueKey(item.tid, __i))}
        {#if lastSeenBoundaryTid !== null && item.tid === lastSeenBoundaryTid}
          <div class="flex items-center justify-center py-0.5">
            <button
              type="button"
              data-testid="feed-last-seen-divider"
              class="inline-flex cursor-pointer items-center gap-1.5 rounded-full border border-line bg-panel px-3.5 py-1 text-xs font-medium text-accent-text transition-colors hover:bg-hover active:scale-95"
              onclick={onRefresh}
            >
              上次看到这里 · 点击查看最新
            </button>
          </div>
        {/if}
        <HomeFeedCard
          {item}
          options={{ onhide: onHideItem }}
          {onOpenForum}
          {onOpenThread}
          {onPrefetchThread}
        />
      {/each}
    </div>

    {#if items.length > 0}
      <div bind:this={bottomSentinel} class="mt-4 flex flex-col items-center justify-center gap-2 max-md:px-4">
        {#if loadingMore}
          <div class="inline-flex items-center gap-1.5 py-1.5 text-xs text-ink-3">
            <LoaderCircle size={13} class="animate-spin" />正在加载下一批推荐…
          </div>
        {:else}
          <button
            type="button"
            data-testid="feed-load-more-btn"
            class="btn h-9 min-w-[156px] rounded-full px-5 text-xs"
            onclick={onLoadMore}
          >
            {hasMore ? '继续加载更多推荐' : '换一批推荐追加到下方'}
          </button>
        {/if}
      </div>
    {/if}
  {/if}
</div>
