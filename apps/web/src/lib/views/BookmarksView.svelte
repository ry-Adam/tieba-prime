<script lang="ts">
  import { untrack } from 'svelte';
  import { uniqueKey } from '$lib/utils/dedupe';
  import Bookmark from 'lucide-svelte/icons/bookmark';
  import LogIn from 'lucide-svelte/icons/log-in';
  import Search from 'lucide-svelte/icons/search';
  import X from 'lucide-svelte/icons/x';
  import { api, errorText } from '$lib/api';
  import LazyView from '$lib/components/shell/LazyView.svelte';
  import Badge from '$lib/components/ui/Badge.svelte';
  import Segmented from '$lib/components/ui/Segmented.svelte';
  import State from '$lib/components/ui/State.svelte';
  import PullToRefresh from '$lib/components/ui/PullToRefresh.svelte';
  import { data } from '$lib/stores/data.svelte';
  import { swrCache } from '$lib/stores/swr-cache';
  import { ui } from '$lib/stores/ui.svelte';
  import { workspace } from '$lib/stores/workspace.svelte';
  import type { BookmarkItem, OfficialBookmarkItem } from '$lib/types';
  import { forumTitle, timeAgo, toDate } from '$lib/utils/format';

  type FilterTab = 'all' | 'official' | 'local' | 'archives';

  const loadOfflineArchivesPane = () => import('$lib/components/browse/OfflineArchivesPane.svelte');

  interface DisplayBookmark {
    tid: number;
    fid: number;
    fname: string;
    title: string;
    authorName: string;
    lastFloor: number;
    lastPage: number;
    lastPid: number | null;
    note: string;
    isUpdated: boolean;
    isDeleted: boolean;
    hasLocal: boolean;
    hasOfficial: boolean;
    sortTime: number;
    displayTime: number | string;
  }

  const PAGE_SIZE = 30;
  const FLOORS_PER_PAGE = 30;
  const BOOKMARKS_FRESH_MS = 45_000;
  const initialBookmarks = swrCache.getBookmarks();

  let filter = $state<FilterTab>('all');
  let query = $state('');
  let localItems = $state<BookmarkItem[]>(initialBookmarks?.local ?? []);
  let officialItems = $state<OfficialBookmarkItem[]>(initialBookmarks?.official ?? []);
  let officialOffset = $state(initialBookmarks?.offset ?? 0);
  let officialHasMore = $state(initialBookmarks?.more ?? false);

  let loading = $state(untrack(() => !initialBookmarks));
  let loadingMore = $state(false);
  let removingTid = $state<number | null>(null);
  let localError = $state<string | null>(null);
  let officialError = $state<string | null>(null);

  let seq = 0;

  const account = $derived(data.defaultAccount);

  function localTimestamp(item: BookmarkItem): number {
    return toDate(item.updated_at)?.getTime() ?? toDate(item.created_at)?.getTime() ?? 0;
  }

  function officialTimestamp(item: OfficialBookmarkItem): number {
    return item.update_time > 0 ? (item.update_time < 1e12 ? item.update_time * 1000 : item.update_time) : 0;
  }

  function fromLocal(item: BookmarkItem): DisplayBookmark {
    return {
      tid: item.tid,
      fid: item.fid,
      fname: item.fname,
      title: item.title || '（无标题）',
      authorName: item.author_name,
      lastFloor: item.last_floor,
      lastPage: item.last_page,
      lastPid: null,
      note: item.note,
      isUpdated: false,
      isDeleted: false,
      hasLocal: true,
      hasOfficial: false,
      sortTime: localTimestamp(item),
      displayTime: item.updated_at || item.created_at,
    };
  }

  function fromOfficial(item: OfficialBookmarkItem, local?: BookmarkItem): DisplayBookmark {
    const offTs = officialTimestamp(item);
    const locTs = local ? localTimestamp(local) : 0;
    const useLocalTime = locTs > offTs;
    return {
      tid: item.tid,
      fid: item.fid || local?.fid || 0,
      fname: item.fname || local?.fname || '',
      title: item.title || local?.title || '（无标题）',
      authorName: item.author_name || local?.author_name || '',
      lastFloor: local?.last_floor ?? 0,
      lastPage: local?.last_page ?? 0,
      lastPid: item.last_pid,
      note: local?.note ?? '',
      isUpdated: item.is_updated,
      isDeleted: item.is_deleted,
      hasLocal: Boolean(local),
      hasOfficial: true,
      sortTime: Math.max(offTs, locTs),
      displayTime: useLocalTime ? (local?.updated_at || local?.created_at || item.update_time) : item.update_time,
    };
  }

  const localByTid = $derived(new Map(localItems.map((item) => [item.tid, item])));

  const mergedAll = $derived.by<DisplayBookmark[]>(() => {
    // eslint-disable-next-line svelte/prefer-svelte-reactivity -- local merge Map inside $derived.by
    const byTid = new Map<number, DisplayBookmark>();
    for (const off of officialItems) {
      byTid.set(off.tid, fromOfficial(off, localByTid.get(off.tid)));
    }
    for (const loc of localItems) {
      if (!byTid.has(loc.tid)) {
        byTid.set(loc.tid, fromLocal(loc));
      }
    }
    return [...byTid.values()].sort((a, b) => b.sortTime - a.sortTime);
  });

  const officialList = $derived.by<DisplayBookmark[]>(() =>
    officialItems.map((item) => fromOfficial(item, localByTid.get(item.tid))),
  );

  const localList = $derived.by<DisplayBookmark[]>(() =>
    [...localItems].map(fromLocal).sort((a, b) => b.sortTime - a.sortTime),
  );

  const activeList = $derived(
    filter === 'all' ? mergedAll : filter === 'official' ? officialList : localList,
  );

  const filteredList = $derived.by(() => {
    const keyword = query.trim().toLowerCase();
    if (!keyword) return activeList;
    return activeList.filter(
      (item) =>
        item.title.toLowerCase().includes(keyword) ||
        item.fname.toLowerCase().includes(keyword) ||
        item.authorName.toLowerCase().includes(keyword) ||
        item.note.toLowerCase().includes(keyword),
    );
  });

  const filterOptions = $derived([
    { value: 'all' as FilterTab, label: '全部', count: mergedAll.length || undefined },
    { value: 'official' as FilterTab, label: '云端收藏', count: officialItems.length || undefined },
    { value: 'local' as FilterTab, label: '本机书签', count: localItems.length || undefined },
    { value: 'archives' as FilterTab, label: '离线存档' },
  ]);

  const activeError = $derived.by(() => {
    if (filter === 'local') return localError;
    if (filter === 'official') return officialError;
    if (localError && officialError) return localError;
    return null;
  });

  const partialWarning = $derived.by(() => {
    if (filter !== 'all') return null;
    if (officialError && !localError && account) return `云端收藏同步失败：${officialError}`;
    if (localError && !officialError) return `本机书签加载失败：${localError}`;
    return null;
  });

  async function loadAll(initial = false, force = false) {
    const currentAccount = account;
    const targetScope = currentAccount?.id ?? 'guest';
    const cached = swrCache.getBookmarks();
    if (!force && cached && swrCache.isFreshBookmarks(BOOKMARKS_FRESH_MS)) {
      localItems = cached.local;
      officialItems = cached.official;
      officialOffset = cached.offset;
      officialHasMore = cached.more;
      loading = false;
      return;
    }

    const mine = ++seq;
    if (initial && cached) {
      localItems = cached.local;
      officialItems = cached.official;
      officialOffset = cached.offset;
      officialHasMore = cached.more;
      loading = false;
    }
    if (initial && !cached) loading = true;
    localError = null;
    officialError = null;

    const [localRes, officialRes] = await Promise.allSettled([
      api.bookmarks(),
      currentAccount ? api.getOfficialBookmarks(0, PAGE_SIZE) : Promise.resolve(null),
    ]);

    if (mine !== seq) return;

    if (localRes.status === 'fulfilled') {
      localItems = localRes.value;
    } else {
      localError = errorText(localRes.reason) || '本机书签加载失败';
    }

    if (!currentAccount) {
      officialItems = [];
      officialOffset = 0;
      officialHasMore = false;
    } else if (officialRes.status === 'fulfilled' && officialRes.value) {
      officialItems = officialRes.value.items;
      officialOffset = officialRes.value.offset + officialRes.value.items.length;
      officialHasMore = officialRes.value.has_more;
    } else if (officialRes.status === 'rejected') {
      officialError = errorText(officialRes.reason) || '云端收藏加载失败';
    }

    if (!localError && !officialError) {
      swrCache.setBookmarks(
        {
          local: localItems,
          official: officialItems,
          offset: officialOffset,
          more: officialHasMore,
        },
        targetScope,
      );
    }
    loading = false;
  }

  async function loadMoreOfficial() {
    if (!account || loadingMore || !officialHasMore) return;
    const mine = seq;
    loadingMore = true;
    try {
      const page = await api.getOfficialBookmarks(officialOffset, PAGE_SIZE);
      if (mine !== seq) return;
      const seen = new Set(officialItems.map((item) => item.tid));
      const appended = page.items.filter((item) => !seen.has(item.tid));
      officialItems = [...officialItems, ...appended];
      officialOffset = page.offset + page.items.length;
      officialHasMore = page.has_more;
    } catch (e) {
      if (mine !== seq) return;
      const msg = errorText(e);
      if (msg) ui.toast(msg, 'danger');
    } finally {
      if (mine === seq) loadingMore = false;
    }
  }

  async function removeLocalBookmark(tid: number) {
    if (removingTid === tid) return;
    removingTid = tid;
    try {
      await api.deleteBookmark(tid);
      localItems = localItems.filter((item) => item.tid !== tid);
      swrCache.setBookmarks(
        {
          local: localItems,
          official: officialItems,
          offset: officialOffset,
          more: officialHasMore,
        },
        account?.id ?? 'guest',
      );
      ui.toast('已取消本机书签', 'success');
    } catch (e) {
      const msg = errorText(e);
      if (msg) ui.toast(msg, 'danger');
    } finally {
      if (removingTid === tid) removingTid = null;
    }
  }

  function openBookmark(item: DisplayBookmark) {
    const floor =
      item.lastFloor > 1
        ? item.lastFloor
        : item.lastPage > 1
          ? (item.lastPage - 1) * FLOORS_PER_PAGE + 1
          : undefined;
    swrCache.seedThreadPreview({
      tid: item.tid,
      fid: item.fid || undefined,
      fname: item.fname || undefined,
      title: item.title || undefined,
      author_name: item.authorName || undefined,
    });
    workspace.openThread({
      tid: item.tid,
      fid: item.fid || undefined,
      pid: !floor && item.lastPid && item.lastPid > 0 ? item.lastPid : undefined,
      floor,
      title: item.title || undefined,
    });
  }

  $effect(() => {
    data.accounts.ensure();
  });

  // 页面打开过就一直挂着：换号时整页重载，切回来时按新鲜度静默刷新
  let loadedKey: string | null = null;
  $effect(() => {
    const accountKey = account?.id ?? 'guest';
    if (workspace.activeId !== 'page:bookmarks') return;
    untrack(() => {
      const switched = loadedKey !== null && loadedKey !== accountKey;
      if (switched) {
        swrCache.setScope(accountKey);
        const nextCached = swrCache.getBookmarks();
        localItems = nextCached?.local ?? [];
        officialItems = nextCached?.official ?? [];
        officialOffset = nextCached?.offset ?? 0;
        officialHasMore = nextCached?.more ?? false;
        loading = !nextCached;
      }
      void loadAll(loadedKey !== accountKey, switched);
      loadedKey = accountKey;
    });
  });
</script>

<PullToRefresh class="scroll-y h-full bg-bg" onRefresh={() => loadAll(false, true)}>
  <div class="mx-auto max-w-[720px] space-y-4 px-5 pt-5 pb-[calc(32px+env(safe-area-inset-bottom))] max-md:space-y-3 max-md:px-3.5 max-md:pt-3">
    <header class="flex flex-wrap items-start justify-between gap-3 px-1 max-md:hidden">
      <div class="min-w-0">
        <h1 class="text-lg font-semibold text-ink">我的收藏</h1>
      </div>
    </header>

    <div class="space-y-3 rounded-2xl border border-line bg-panel p-3.5 max-md:p-3">
      <div class="min-w-0">
        <Segmented
          bind:value={filter}
          options={filterOptions}
          label="收藏来源筛选"
          full={false}
        />
      </div>
      {#if filter !== 'archives'}
      <div class="relative">
        <Search size={15} class="pointer-events-none absolute top-1/2 left-3 -translate-y-1/2 text-ink-3" />
        <input
          type="search"
          class="field h-9 pr-8 pl-9"
          bind:value={query}
          placeholder="搜索收藏标题、贴吧或作者…"
          aria-label="搜索收藏"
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
      {/if}
    </div>

    {#if !account && filter === 'all'}
      <div class="flex flex-wrap items-center justify-between gap-2.5 rounded-2xl border border-line bg-panel px-4 py-3 text-xs text-ink-2">
        <span>未登录贴吧账号，当前仅显示本机书签，登录后可同步云端收藏。</span>
        <button
          type="button"
          class="btn btn-primary h-7 shrink-0 px-3 text-xs"
          onclick={() => ui.openLogin()}
        >
          <LogIn size={13} />去登录
        </button>
      </div>
    {/if}

    {#if partialWarning}
      <div class="flex items-center justify-between gap-2 rounded-2xl border border-line bg-warn-soft px-4 py-2.5 text-xs text-warn-text" role="status">
        <span class="min-w-0 flex-1">{partialWarning}</span>
        <button type="button" class="shrink-0 underline underline-offset-2" onclick={() => void loadAll(false, true)}>重试</button>
      </div>
    {/if}

    {#if filter === 'archives'}
      <LazyView loader={loadOfflineArchivesPane} />
    {:else if loading}
      <div class="divide-y divide-line overflow-hidden rounded-2xl border border-line bg-panel" aria-busy="true" aria-label="正在加载收藏">
        {#each [0, 1, 2, 3, 4] as row (row)}
          <div class="space-y-2.5 px-4 py-3.5">
            <span class="block h-4 w-4/5 animate-pulse rounded-sm bg-sunken"></span>
            <div class="flex items-center gap-2">
              <span class="h-4 w-16 animate-pulse rounded-full bg-sunken"></span>
              <span class="h-3.5 w-20 animate-pulse rounded-sm bg-sunken/80"></span>
              <span class="ml-auto h-3.5 w-14 animate-pulse rounded-sm bg-sunken/70"></span>
            </div>
          </div>
        {/each}
      </div>
    {:else if filter === 'official' && !account}
      <div class="rounded-2xl border border-line bg-panel">
        <State
          icon={LogIn}
          title="登录后查看云端收藏"
          text="登录贴吧账号后，你在贴吧里收藏的贴子会自动同步到这里。"
        >
          <button type="button" class="btn btn-primary" onclick={() => ui.openLogin()}>
            <LogIn size={14} />立即登录
          </button>
          <button type="button" class="btn" onclick={() => (filter = 'local')}>查看本机书签</button>
        </State>
      </div>
    {:else if activeError && !activeList.length}
      <div class="rounded-2xl border border-line bg-panel">
        <State
          icon={Bookmark}
          title="收藏加载失败"
          text={activeError}
          retry={() => void loadAll(true, true)}
        />
      </div>
    {:else if filteredList.length}
      <ul class="divide-y divide-line overflow-hidden rounded-2xl border border-line bg-panel">
        {#each filteredList as item, __i (uniqueKey(item.tid, __i))}
          <li class="flex items-stretch transition-colors hover:bg-hover/60">
            <button
              type="button"
              class="flex min-w-0 flex-1 flex-col gap-1.5 px-4 py-3.5 text-left active:bg-press"
              onclick={() => openBookmark(item)}
            >
              <div class="flex items-start gap-2">
                <span class="line-clamp-2 min-w-0 flex-1 text-[15px] leading-snug font-medium text-ink">
                  {item.title}
                </span>
                {#if item.isUpdated}
                  <Badge tone="info">有新回复</Badge>
                {:else if item.isDeleted}
                  <Badge tone="warn">原帖已删</Badge>
                {/if}
              </div>
              <div class="flex flex-wrap items-center gap-x-2 gap-y-1 text-xs text-ink-3">
                {#if item.fname}
                  <span class="inline-flex max-w-36 items-center truncate rounded-full bg-sunken px-2 py-0.5 text-[11px] font-medium text-ink-2">
                    {forumTitle(item.fname)}
                  </span>
                {/if}
                {#if item.authorName}
                  <span class="max-w-32 truncate">{item.authorName}</span>
                {/if}
                {#if item.lastFloor > 1}
                  <span class="font-medium text-accent-text">读到第 {item.lastFloor} 楼</span>
                {:else if item.lastPage > 1}
                  <span class="font-medium text-accent-text">读到第 {item.lastPage} 页</span>
                {/if}
                {#if filter === 'all'}
                  <span class="text-[11px] text-ink-3">
                    {item.hasOfficial && item.hasLocal ? '云端 · 本机' : item.hasOfficial ? '云端' : '本机'}
                  </span>
                {/if}
                {#if timeAgo(item.displayTime)}
                  <time class="ml-auto shrink-0 tabular-nums">{timeAgo(item.displayTime)}</time>
                {/if}
              </div>
              {#if item.note.trim()}
                <p class="line-clamp-1 text-xs text-ink-2">备注：{item.note.trim()}</p>
              {/if}
            </button>
            {#if item.hasLocal}
              <div class="flex shrink-0 items-center pr-2.5">
                <button
                  type="button"
                  class="btn btn-quiet btn-icon size-9 text-accent-text hover:text-danger-text"
                  disabled={removingTid === item.tid}
                  aria-label="取消本机书签"
                  title="取消本机书签"
                  onclick={() => void removeLocalBookmark(item.tid)}
                >
                  <Bookmark size={16} class="fill-current" />
                </button>
              </div>
            {/if}
          </li>
        {/each}
      </ul>

      {#if filter !== 'local' && officialHasMore && !query.trim()}
        <div class="flex justify-center pt-1">
          <button
            type="button"
            class="btn h-9 px-5 text-xs"
            disabled={loadingMore}
            onclick={() => void loadMoreOfficial()}
          >
            {loadingMore ? '正在加载更多…' : '加载更多云端收藏'}
          </button>
        </div>
      {/if}
    {:else if query.trim()}
      <div class="rounded-2xl border border-line bg-panel">
        <State
          icon={Search}
          title="暂无相关收藏"
        >
          <button type="button" class="btn" onclick={() => (query = '')}>清空搜索</button>
        </State>
      </div>
    {:else}
      <div class="rounded-2xl border border-line bg-panel">
        <State
          icon={Bookmark}
          title={filter === 'official' ? '暂无云端收藏' : filter === 'local' ? '暂无本机书签' : '暂无收藏'}
        />
      </div>
    {/if}
  </div>
</PullToRefresh>
