<script lang="ts">
  import { untrack } from 'svelte';
  import { dedupeBy, uniqueKey } from '$lib/utils/dedupe';
  import LoaderCircle from 'lucide-svelte/icons/loader-circle';
  import MessagesSquare from 'lucide-svelte/icons/messages-square';
  import RefreshCw from 'lucide-svelte/icons/refresh-cw';
  import { api, errorText } from '$lib/api';
  import { data } from '$lib/stores/data.svelte';
  import { swrCache } from '$lib/stores/swr-cache';
  import { workspace } from '$lib/stores/workspace.svelte';
  import type { ForumFeedMeta, ThreadSummary } from '$lib/types';
  import { displayName } from '$lib/utils/format';
  import { prefetchOnIntent } from '$lib/utils/prefetch';
  import Badge from '../ui/Badge.svelte';
  import State from '../ui/State.svelte';
  import ThreadRow from './ThreadRow.svelte';

  let {
    fid,
    fname = '',
    sort,
    goodOnly = false,
    cid = null,
    tabId = null,
    tabType = null,
    tabName = null,
    isGeneralTab = null,
    reload,
    scroller,
    onmeta,
    onresolved,
  }: {
    fid: number;
    fname?: string;
    sort: number;
    goodOnly?: boolean;
    cid?: number | null;
    tabId?: number | null;
    tabType?: number | null;
    tabName?: string | null;
    isGeneralTab?: boolean | null;
    reload: number;
    scroller?: HTMLElement;
    onmeta?: (meta: ForumFeedMeta) => void;
    onresolved?: (fid: number, fname?: string) => void;
  } = $props();

  let threads = $state<ThreadSummary[]>([]);
  let page = $state(0);
  let nextPage = $state(1);
  let hasMore = $state(true);
  let loading = $state(false);
  let refreshing = $state(false);
  let error = $state<string | null>(null);
  let pendingFresh = $state<{
    threads: ThreadSummary[];
    page: number;
    nextPage: number;
    hasMore: boolean;
  } | null>(null);
  let lastKey = '';
  let lastReload = -1;
  let seq = 0;

  // 精华 / 原生分区完全信任服务端返回值，避免百度未标 is_good 字段时前端二次误杀
  const pinned = $derived(
    goodOnly || tabId ? [] : dedupeBy(threads.filter((t) => t.is_top), (t) => t.tid),
  );
  const normal = $derived(dedupeBy(threads.filter((t) => !t.is_top && !t.is_ad), (t) => t.tid));

  function applyPendingFresh() {
    if (!pendingFresh) return;
    threads = pendingFresh.threads;
    page = pendingFresh.page;
    nextPage = pendingFresh.nextPage;
    hasMore = pendingFresh.hasMore;
    pendingFresh = null;
    scroller?.scrollTo({ top: 0, behavior: 'smooth' });
  }

  function openThreadWithSeed(thread: ThreadSummary) {
    data.seedThread(thread);
    swrCache.seedThreadPreview({
      tid: thread.tid,
      fid: thread.fid || fid,
      fname: thread.fname || fname,
      forum_avatar:
        data.forum(thread.fid || fid)?.avatar_url ||
        swrCache.getForumPreview(thread.fid || fid)?.avatar_url ||
        undefined,
      title: thread.title,
      author_name: displayName(thread.author),
      author_avatar: thread.author.avatar_url,
      author_portrait: thread.author.portrait,
      author_level: thread.author.level,
      author_ip: thread.author.ip_location || undefined,
      author_is_bawu: thread.author.is_bawu,
      author_user_id: thread.author.user_id || undefined,
      author_tieba_uid: thread.author.tieba_uid || undefined,
      author_user_name: thread.author.user_name || undefined,
      reply_num: thread.reply_num,
      view_num: thread.view_num,
      agree_num: thread.agree_num,
      create_time: thread.create_time,
      excerpt: thread.snippet,
      is_good: thread.is_good,
      is_top: thread.is_top,
      images: thread.images.length ? thread.images : undefined,
    });
    workspace.openThread({ tid: thread.tid, fid, title: thread.title });
  }

  const MAX_AUTO_SKIP_PAGES = 3;

  function visibleThreadCount(items: ThreadSummary[]): number {
    return items.filter((t) => (!goodOnly && !tabId && t.is_top) || (!t.is_top && !t.is_ad)).length;
  }

  async function load(next: number, isManualReload = false, autoSkipped = 0) {
    const mine = ++seq;
    const cleanFname = fname.trim();
    if (!fid && !cleanFname) {
      loading = false;
      refreshing = false;
      return;
    }
    const isDefaultFeed = !cid && !tabId;
    const key = `${fid}:${cleanFname}:${sort}:${goodOnly ? 1 : 0}:${cid ?? 0}:${tabId ?? 0}:${tabType ?? 0}`;
    const keyChanged = key !== lastKey;
    if (next === 1) {
      if (keyChanged) {
        lastKey = key;
        pendingFresh = null;
        const cached =
          fid > 0 && isDefaultFeed ? swrCache.getFeed(fid, sort, goodOnly) : null;
        if (cached && cached.threads.length > 0) {
          threads = cached.threads;
          page = cached.page;
          nextPage = cached.page + 1;
          hasMore = cached.hasMore;
        } else {
          threads = [];
          page = 0;
          nextPage = 1;
          hasMore = true;
        }
      } else {
        const cached =
          fid > 0 && isDefaultFeed ? swrCache.getFeed(fid, sort, goodOnly) : null;
        if (cached && threads.length === 0) {
          threads = cached.threads;
          page = cached.page;
          nextPage = cached.page + 1;
          hasMore = cached.hasMore;
        }
      }
      refreshing = threads.length > 0;
    }
    loading = next > 1 || threads.length === 0;
    error = null;
    try {
      const result = await api.threads(fid, next, sort, undefined, {
        fname: cleanFname || undefined,
        goodOnly,
        cid,
        tabId,
        tabType,
        tabName,
        isGeneralTab,
        forceRefresh: isManualReload && next === 1,
      });
      if (mine !== seq) return;
      const resolvedFid =
        fid > 0
          ? fid
          : result.fid && result.fid > 0
            ? result.fid
            : (result.items.find((t) => t.fid > 0)?.fid ?? 0);
      if (result.meta) {
        onmeta?.(result.meta);
      }
      const serverNextPage = result.next_page && result.next_page > next ? result.next_page : next + 1;
      if (next === 1) {
        const scrollTop = scroller?.scrollTop ?? 0;
        const scrolledDeep = !keyChanged && !isManualReload && threads.length > 0 && (scrollTop >= 120 || page > 1);
        const topChanged =
          threads.length > 0 &&
          result.items.length > 0 &&
          result.items[0].tid !== threads[0].tid;

        if (resolvedFid > 0 && isDefaultFeed) {
          swrCache.setFeed(resolvedFid, sort, goodOnly, {
            threads: result.items,
            page: 1,
            hasMore: result.has_more,
          });
        }
        if (fid <= 0 && resolvedFid > 0) {
          onresolved?.(resolvedFid, result.fname ?? (cleanFname || undefined));
        }

        if (scrolledDeep && topChanged) {
          pendingFresh = {
            threads: result.items,
            page: 1,
            nextPage: serverNextPage,
            hasMore: result.has_more,
          };
        } else {
          threads = result.items;
          page = 1;
          nextPage = serverNextPage;
          hasMore = result.has_more;
          pendingFresh = null;
          // 第一页全部被过滤/去广告清空且仍有下一页时，自动续页（最多连续 3 页防止死循环）
          if (visibleThreadCount(threads) === 0 && result.has_more && autoSkipped < MAX_AUTO_SKIP_PAGES) {
            await load(serverNextPage, false, autoSkipped + 1);
            return;
          }
        }
      } else {
        const known = new Set(threads.map((t) => t.tid));
        threads = [...threads, ...result.items.filter((t) => !known.has(t.tid))];
        page = next;
        nextPage = serverNextPage;
        hasMore = result.has_more;
        if (visibleThreadCount(threads) === 0 && result.has_more && autoSkipped < MAX_AUTO_SKIP_PAGES) {
          await load(serverNextPage, false, autoSkipped + 1);
          return;
        }
      }
    } catch (e) {
      if (mine === seq) error = errorText(e);
    } finally {
      if (mine === seq) {
        loading = false;
        refreshing = false;
      }
    }
  }

  $effect(() => {
    void [fid, fname, sort, goodOnly, cid, tabId, tabType, tabName, isGeneralTab, reload];
    untrack(() => {
      const manual = lastReload !== -1 && reload !== lastReload;
      lastReload = reload;
      void load(1, manual);
    });
  });

  /** 快到底部时自动取下一页；出错或首页刷新中停下，避免误取消刷新 */
  function autoload(node: HTMLElement) {
    const observer = new IntersectionObserver(
      ([entry]) => {
        if (entry.isIntersecting && !loading && !refreshing && !error && hasMore) void load(nextPage);
      },
      { rootMargin: '600px' },
    );
    observer.observe(node);
    return () => observer.disconnect();
  }

  const remove = (tid: number) => {
    threads = threads.filter((t) => t.tid !== tid);
    if (pendingFresh) {
      pendingFresh = {
        ...pendingFresh,
        threads: pendingFresh.threads.filter((t) => t.tid !== tid),
      };
    }
    swrCache.removeThread(tid);
  };

  $effect(() => {
    const deleted = data.deletedTids;
    if (!deleted.length) return;
    untrack(() => {
      const deletedSet = new Set(deleted);
      if (threads.some((t) => deletedSet.has(t.tid))) {
        threads = threads.filter((t) => !deletedSet.has(t.tid));
      }
      if (pendingFresh && pendingFresh.threads.some((t) => deletedSet.has(t.tid))) {
        pendingFresh = {
          ...pendingFresh,
          threads: pendingFresh.threads.filter((t) => !deletedSet.has(t.tid)),
        };
      }
    });
  });
</script>

{#if !pinned.length && !normal.length}
  {#if error}<State title="帖子加载失败" text={error} retry={() => load(1)} />
  {:else if loading || page === 0}
    <div class="divide-y divide-line" aria-busy="true" aria-label="正在加载帖子" data-testid="forum-threads-skeleton">
      {#each [0, 1, 2, 3, 4] as row (row)}
        <div class="flex gap-2.5 px-4 py-2.5 max-md:px-3.5">
          <div class="size-8 shrink-0 animate-pulse rounded-full bg-sunken"></div>
          <div class="min-w-0 flex-1">
            <div class="flex h-4 items-center gap-1.5">
              <div class="h-3 w-20 animate-pulse rounded-sm bg-sunken"></div>
              <div class="ml-auto h-3 w-12 animate-pulse rounded-sm bg-sunken/80"></div>
            </div>
            <div class="mt-2 h-4 animate-pulse rounded-sm bg-sunken {row % 2 === 0 ? 'w-4/5' : 'w-2/3'}"></div>
            <div class="mt-1.5 h-3.5 w-full animate-pulse rounded-sm bg-sunken/75"></div>
            <div class="mt-1 h-3.5 w-3/4 animate-pulse rounded-sm bg-sunken/65"></div>
            <div class="mt-1.5 flex min-h-8 items-center gap-3">
              <div class="h-4 w-10 animate-pulse rounded-sm bg-sunken/70"></div>
              <div class="h-4 w-10 animate-pulse rounded-sm bg-sunken/70"></div>
              <div class="h-4 w-10 animate-pulse rounded-sm bg-sunken/70"></div>
              <div class="ml-auto size-5 animate-pulse rounded-sm bg-sunken/60"></div>
            </div>
          </div>
        </div>
      {/each}
    </div>
  {:else}<State icon={MessagesSquare} title={goodOnly ? '暂无相关帖子' : '暂无帖子'} />{/if}
{:else}
  <div class="relative">
    {#if pendingFresh}
      <div class="sticky top-2 z-20 flex justify-center py-2">
        <button
          type="button"
          class="inline-flex items-center gap-1.5 rounded-full bg-accent px-4 py-1.5 text-xs font-medium text-white shadow-md transition-transform hover:opacity-95 active:scale-95"
          data-testid="forum-fresh-feed-pill"
          onclick={applyPendingFresh}
        >
          <RefreshCw size={12} />
          <span>贴吧有新贴 · 点击查看</span>
        </button>
      </div>
    {:else if (loading || refreshing) && page >= 1}
      <div class="pointer-events-none sticky top-2 z-10 float-right mr-3 inline-flex items-center gap-1 rounded-full border border-line bg-panel/90 px-2 py-0.5 text-[11px] text-ink-3 shadow-sm backdrop-blur-sm">
        <LoaderCircle size={11} class="animate-spin" />更新中
      </div>
    {/if}
    {#if pinned.length}
      <div class="border-b border-line/70 px-4 py-2 md:px-5">
        <div class="flex flex-col gap-1 rounded-xl border border-line/80 bg-panel/70 p-1.5">
          {#each pinned as thread, __i (uniqueKey(thread.tid, __i))}
            <button
              type="button"
              class="flex w-full items-center gap-2 rounded-lg px-2 py-1.5 text-left text-[13px] transition-colors hover:bg-hover"
              {@attach prefetchOnIntent(() => swrCache.prefetchThread(thread.tid, fid))}
              onclick={() => openThreadWithSeed(thread)}
            >
              <Badge tone="accent">置顶</Badge>
              <span class="min-w-0 flex-1 truncate font-medium text-ink-2">{thread.title}</span>
            </button>
          {/each}
        </div>
      </div>
    {/if}
    {#each normal as thread, __i (uniqueKey(thread.tid, __i))}
      <ThreadRow {thread} forumFid={fid} onremove={() => remove(thread.tid)} />
    {/each}
  </div>
  {#if error}<State compact text={error} retry={() => load(nextPage)} />
  {:else if hasMore}
    {#key nextPage}<div {@attach autoload}><State compact loading /></div>{/key}
  {:else}<p class="mx-auto flex max-w-60 items-center gap-3 py-5 text-xs text-ink-3 before:h-px before:flex-1 before:bg-line after:h-px after:flex-1 after:bg-line">没有更多了</p>{/if}
{/if}
