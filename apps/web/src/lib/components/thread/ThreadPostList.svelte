<script lang="ts">
  import LoaderCircle from 'lucide-svelte/icons/loader-circle';
  import PostCard from '$lib/components/browse/PostCard.svelte';
  import State from '$lib/components/ui/State.svelte';
  import type { CommentItem, PostItem, ThreadDetail, ThreadSummary } from '$lib/types';
  import { uniqueKey } from '$lib/utils/dedupe';

  interface Props {
    detail: ThreadDetail | null;
    thread: ThreadSummary | undefined;
    posts: PostItem[];
    page: number;
    firstLoadedPage?: number;
    loading: boolean;
    loadingMore?: boolean;
    loadingEarlier?: boolean;
    loadMoreError?: string | null;
    error: string | null;
    staleView: boolean;
    searchQuery: string;
    lzOnly: boolean;
    targetPid: number | null;
    targetCid: number | null;
    agreedMap: Record<string, boolean>;
    agreeBusyMap: Record<string, boolean>;
    commentRefreshSeq: Record<number, number>;
    pendingReplyIds: Record<number, boolean>;
    agreeCountOf: (key: string, base: number) => number;
    onLoadPage: (p: number) => void;
    onLoadMore?: () => void;
    onLoadEarlier?: () => void;
    scroller?: HTMLElement | null;
    onCloseTab: () => void;
    onRemovePost: (pid: number) => void;
    onToggleAgree: (post: PostItem) => void;
    onReplyFloor: (post: PostItem) => void;
    onReplyComment: (post: PostItem, comment: CommentItem) => void;
    onDeletedComment?: (pid: number, cid: number) => void;
    onOpenComments: (post: PostItem) => void;
  }

  let {
    detail,
    thread,
    posts,
    page,
    firstLoadedPage = 1,
    loading,
    loadingMore = false,
    loadingEarlier = false,
    loadMoreError = null,
    error,
    staleView,
    searchQuery,
    lzOnly,
    targetPid,
    targetCid,
    agreedMap,
    agreeBusyMap,
    commentRefreshSeq,
    pendingReplyIds,
    agreeCountOf,
    onLoadPage,
    onLoadMore,
    onLoadEarlier,
    scroller = null,
    onCloseTab,
    onRemovePost,
    onToggleAgree,
    onReplyFloor,
    onReplyComment,
    onDeletedComment,
    onOpenComments,
  }: Props = $props();

  let sentinelEl = $state<HTMLDivElement | null>(null);

  $effect(() => {
    const el = sentinelEl;
    if (!el || !onLoadMore || !detail?.has_more || loading || loadingMore || loadMoreError || searchQuery.trim()) {
      return;
    }
    const root = scroller ?? (el.closest('[data-thread-scroller]') as HTMLElement | null);
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((entry) => entry.isIntersecting)) {
          onLoadMore();
        }
      },
      { root, rootMargin: '360px 0px', threshold: 0 },
    );
    observer.observe(el);
    return () => observer.disconnect();
  });
</script>

{#if !detail || !thread}
  {#if error && !loading}
    <State title="帖子加载失败" text={error} retry={() => onLoadPage(page)} />
  {:else}
    <div class="divide-y divide-line" aria-busy="true" aria-label="正在加载楼层">
      {#each [0, 1, 2] as row (row)}
        <div class="flex gap-2.5 px-5 py-3.5 max-md:px-3.5">
          <span class="size-[34px] shrink-0 animate-pulse rounded-full bg-sunken"></span>
          <div class="min-w-0 flex-1 space-y-2">
            <div class="flex items-center gap-2">
              <span class="h-3.5 w-24 animate-pulse rounded-sm bg-sunken"></span>
              <span class="h-3 w-12 animate-pulse rounded-sm bg-sunken"></span>
            </div>
            <span class="block h-3.5 w-11/12 animate-pulse rounded-sm bg-sunken"></span>
            <span class="block h-3.5 animate-pulse rounded-sm bg-sunken {row === 1 ? 'w-3/4' : 'w-2/3'}"></span>
          </div>
        </div>
      {/each}
    </div>
  {/if}
{:else}
  {#if error}<State compact text={error} retry={() => onLoadPage(page)} />{/if}

  {#if firstLoadedPage > 1 && onLoadEarlier}
    <div class="flex justify-center border-b border-line py-2.5">
      <button
        type="button"
        class="inline-flex items-center gap-1.5 rounded-full border border-line bg-surface px-3.5 py-1.5 text-[12px] text-ink-2 transition-colors hover:bg-hover hover:text-ink disabled:opacity-50"
        disabled={loadingEarlier || loading}
        onclick={onLoadEarlier}
      >
        {#if loadingEarlier}
          <LoaderCircle size={13} class="animate-spin" />
          正在加载更早楼层…
        {:else}
          查看更早楼层
        {/if}
      </button>
    </div>
  {/if}

  <div class="transition-opacity {staleView ? 'opacity-60' : ''}">
    {#each posts as post, __i (uniqueKey(post.pid, __i))}
      <div data-pid={post.pid} data-floor={post.floor}>
        <PostCard
          {post}
          {thread}
          target={post.pid === targetPid}
          targetCid={post.pid === targetPid ? targetCid : null}
          agreed={Boolean(agreedMap[String(post.pid)])}
          agreeCount={agreeCountOf(String(post.pid), post.agree_num)}
          agreeBusy={Boolean(agreeBusyMap[String(post.pid)])}
          refreshCommentsSeq={commentRefreshSeq[post.pid] ?? 0}
          pendingIds={pendingReplyIds}
          onremove={() => (post.floor === 1 ? onCloseTab() : onRemovePost(post.pid))}
          onAgree={onToggleAgree}
          onReplyFloor={onReplyFloor}
          onReplyComment={onReplyComment}
          onDeletedComment={onDeletedComment}
          onOpenComments={onOpenComments}
        />
      </div>
    {:else}
      <State compact text={searchQuery.trim() ? '当前已加载楼层没有匹配内容' : lzOnly ? '暂无楼主的发言' : page > 1 ? '这一页没有内容' : '暂无回复，抢个沙发吧'} />
    {/each}
  </div>

  <!-- 原生贴吧风格盖楼底部状态（无出戏的网页翻页栏） -->
  <div class="px-5 py-6 text-center max-md:px-3.5" data-testid="thread-floor-footer">
    {#if detail.has_more}
      <div bind:this={sentinelEl} class="h-1 w-full" aria-hidden="true"></div>
      {#if loadingMore}
        <div class="inline-flex items-center gap-2 text-[12.5px] text-ink-3">
          <LoaderCircle size={14} class="animate-spin text-accent-text" />
          <span>正在加载更多楼层…</span>
        </div>
      {:else if loadMoreError}
        <button
          type="button"
          class="inline-flex items-center gap-1.5 rounded-full border border-line bg-surface px-4 py-1.5 text-[12.5px] text-ink-2 transition-colors hover:bg-hover hover:text-ink"
          onclick={() => onLoadMore?.()}
        >
          加载更多楼层失败，点击重试
        </button>
      {:else if onLoadMore}
        <button
          type="button"
          class="inline-flex items-center gap-1.5 rounded-full border border-line bg-surface px-4 py-1.5 text-[12.5px] text-ink-3 transition-colors hover:bg-hover hover:text-ink"
          onclick={onLoadMore}
        >
          {searchQuery.trim() ? '继续加载更多楼层以扩大搜索' : '加载更多楼层'}
        </button>
      {/if}
    {:else if posts.length > 0}
      <div class="flex items-center justify-center gap-3 text-[12px] text-ink-3 select-none">
        <span class="h-px w-10 bg-line"></span>
        <span>已显示全部楼层</span>
        <span class="h-px w-10 bg-line"></span>
      </div>
    {/if}
  </div>
{/if}
