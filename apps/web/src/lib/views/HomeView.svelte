<script module lang="ts">
  import HomeFeedCard from '$lib/components/home/HomeFeedCard.svelte';
  import type { FeedCardOptions } from '$lib/components/home/home-helpers';
  import { data } from '$lib/stores/data.svelte';
  import { readingPrefs } from '$lib/stores/prefs.svelte';
  import { swrCache } from '$lib/stores/swr-cache';
  import { workspace } from '$lib/stores/workspace.svelte';
  import type { PersonalizedFeedItem } from '$lib/types';

  export type { FeedCardOptions };

  function openCardForum(item: PersonalizedFeedItem) {
    if (!item.fid || !item.fname) return;
    const avatar = item.forum_avatar || undefined;
    swrCache.seedForumPreview({
      fid: item.fid,
      fname: item.fname,
      ...(avatar ? { avatar_url: avatar } : {}),
      ...(item.forum_member_num > 0 ? { member_num: item.forum_member_num } : {}),
      ...(item.forum_post_num > 0 ? { post_num: item.forum_post_num } : {}),
    });
    data.seedForum({ fid: item.fid, fname: item.fname, ...(avatar ? { avatar_url: avatar } : {}) });
    data.recordForumVisit({ fid: item.fid, fname: item.fname, avatar });
    workspace.openForum(item.fid, item.fname);
  }

  const prefetchCardThread = (item: PersonalizedFeedItem) => swrCache.prefetchThread(item.tid, item.fid || undefined);

  function openCardThread(item: PersonalizedFeedItem, focusReplies = false) {
    const seedImages = item.images.length
      ? item.images.map((u) => ({ thumb_url: u, origin_url: u, width: null, height: null }))
      : undefined;
    if (item.fid && item.fname) {
      swrCache.seedForumPreview({
        fid: item.fid,
        fname: item.fname,
        avatar_url: item.forum_avatar || undefined,
        member_num: item.forum_member_num || undefined,
        post_num: item.forum_post_num || undefined,
      });
    }
    swrCache.seedThreadPreview({
      tid: item.tid,
      fid: item.fid,
      fname: item.fname,
      forum_avatar: item.forum_avatar || undefined,
      title: item.title,
      author_name: item.author_name,
      author_avatar: item.author_avatar,
      author_portrait: item.author_portrait,
      reply_num: item.reply_num,
      view_num: item.view_num,
      agree_num: item.agree_num,
      create_time: item.create_time,
      excerpt: item.excerpt,
      is_good: item.is_good,
      is_top: false,
      images: seedImages,
    });
    data.seedThread({
      tid: item.tid,
      fid: item.fid,
      fname: item.fname,
      title: item.title,
      snippet: item.excerpt,
      author: {
        portrait: item.author_portrait,
        user_id: 0,
        tieba_uid: 0,
        user_name: item.author_name,
        nick_name: item.author_name,
        avatar_url: item.author_avatar,
        level: 0,
        ip_location: '',
        is_bawu: false,
        local_note: null,
      },
      reply_num: item.reply_num,
      agree_num: item.agree_num,
      view_num: item.view_num,
      create_time: item.create_time,
      last_time: item.last_time,
      is_top: false,
      is_good: item.is_good,
      is_ad: false,
      images: seedImages ?? [],
      badges: [],
      display_mode: 'normal',
    });
    readingPrefs.markRead(item.tid);
    workspace.openThread({
      tid: item.tid,
      fid: item.fid || undefined,
      title: item.title,
      focusReplies,
    });
  }

  export { feedCard };
</script>

<script lang="ts">
  import { tick, untrack } from 'svelte';
  import { api, errorText } from '$lib/api';
  import HomeHotTopicsStrip from '$lib/components/home/HomeHotTopicsStrip.svelte';
  import HomeRecommendFeed from '$lib/components/home/HomeRecommendFeed.svelte';
  import HomeToolbar from '$lib/components/home/HomeToolbar.svelte';
  import {
    HOT_STALE_MS,
    dedupeFeedItems,
    loadDismissedTids,
    mergeFreshFeedItems,
    persistDismissedTids,
  } from '$lib/components/home/home-helpers';
  import LazyView from '$lib/components/shell/LazyView.svelte';
  import PullToRefresh from '$lib/components/ui/PullToRefresh.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import type { HomeTab } from '$lib/stores/workspace.svelte';
  import type { HotTopicItem, PersonalizedFeedPage } from '$lib/types';
  import { formatActionError } from '$lib/utils/error';

  const loadForumsHub = () => import('$lib/components/home/ForumsHubContent.svelte');

  const FEED_FRESH_MS = 45_000;
  const initialFeed = swrCache.getPersonalizedFeed();
  const initialHotTopics = swrCache.getHotTopics();
  const activeTab = $derived(workspace.homeTab);
  const account = $derived(data.defaultAccount);

  let items = $state<PersonalizedFeedItem[]>(initialFeed?.items ?? []);
  let page = $state(initialFeed?.page || 1);
  let hasMore = $state(true);
  let loading = $state(false);
  let refreshing = $state(false);
  let loadingMore = $state(false);
  let error = $state<string | null>(null);
  let loaded = $state(Boolean(initialFeed));
  let pendingFreshFeed = $state<PersonalizedFeedPage | null>(null);
  let lastSeenBoundaryTid = $state<number | null>(null);
  let scroller = $state<HTMLElement>();
  let bottomSentinel = $state<HTMLElement>();
  let emptyAppendStreak = $state(0);
  let seq = 0;
  let feedOwner: string | null = null;
  let autoFillRounds = 0;

  let hotItems = $state<HotTopicItem[]>(initialHotTopics ?? []);
  let hotLoading = $state(false);
  let hotLoaded = $state(Boolean(initialHotTopics));
  let hotError = $state<string | null>(null);
  let hotSeq = 0;

  /** 「×」掉的推荐，按账号持久化存储，避免刷新重现 */
  let hiddenScope = swrCache.scope;
  const hiddenTids = loadDismissedTids(hiddenScope);
  function syncHiddenScope(nextScope: string) {
    if (nextScope === hiddenScope) return;
    hiddenScope = nextScope;
    hiddenTids.clear();
    for (const id of loadDismissedTids(nextScope)) hiddenTids.add(id);
    const cachedHot = swrCache.getHotTopics();
    hotItems = cachedHot ?? [];
    hotLoaded = Boolean(cachedHot);
    hotError = null;
  }
  $effect(() => swrCache.onScopeChange(syncHiddenScope));

  /** 几个分页共用一个滚动容器，各自记住位置 */
  const scrollTops: Record<HomeTab, number> = { recommend: 0, hot: 0, forums: 0 };

  function selectTab(tab: HomeTab) {
    if (activeTab === tab) scroller?.scrollTo({ top: 0, behavior: 'smooth' });
    else workspace.homeTab = tab;
  }

  function refreshActive() {
    if (activeTab === 'hot') return loadHot(true);
    if (activeTab === 'forums') return Promise.all([data.forums.load(), data.loadSignForums(true)]);
    return loadFeed({ nextPage: 1, refresh: true });
  }

  function hideItem(item: PersonalizedFeedItem) {
    const at = items.findIndex((x) => x.tid === item.tid);
    if (at < 0) return;
    const prevBoundary = lastSeenBoundaryTid;
    hiddenTids.add(item.tid);
    persistDismissedTids(hiddenScope, hiddenTids);
    if (lastSeenBoundaryTid === item.tid) lastSeenBoundaryTid = items[at + 1]?.tid ?? null;
    items = items.toSpliced(at, 1);
    const cached = swrCache.getPersonalizedFeed();
    if (cached) {
      swrCache.setPersonalizedFeed({ ...cached, items: cached.items.filter((x) => x.tid !== item.tid) });
    }
    ui.toast('已隐藏这条推荐', 'info', {
      label: '撤销',
      run: () => {
        hiddenTids.delete(item.tid);
        persistDismissedTids(hiddenScope, hiddenTids);
        if (!items.some((x) => x.tid === item.tid)) {
          const insertAt = Math.min(at, items.length);
          items = [...items.slice(0, insertAt), item, ...items.slice(insertAt)];
          if (prevBoundary === item.tid) lastSeenBoundaryTid = prevBoundary;
        }
      },
    });
  }

  async function fetchFeed(opts: { load_type: number; pn: number; refresh?: boolean }): Promise<PersonalizedFeedPage> {
    const res = await api.getPersonalizedFeed({ rn: 15, ...opts });
    return { ...res, items: dedupeFeedItems(res.items, hiddenTids) };
  }

  async function loadHot(forceRefresh = false) {
    if (!forceRefresh && hotItems.length > 0 && swrCache.isFreshHotTopics(HOT_STALE_MS)) return;
    const scope = swrCache.scope;
    const mine = ++hotSeq;
    const cached = hotItems.length > 0 ? null : swrCache.getHotTopics();
    if (cached && cached.length > 0) {
      hotItems = cached;
      hotLoaded = true;
    }
    hotLoading = true;
    hotError = null;
    try {
      const res = await api.hotTopics({ forceRefresh });
      if (mine !== hotSeq || swrCache.scope !== scope) return;
      const sliced = res.slice(0, 30);
      hotItems = sliced;
      hotLoaded = true;
      swrCache.setHotTopics(sliced, scope);
    } catch (e) {
      if (mine !== hotSeq || swrCache.scope !== scope) return;
      hotError = errorText(e);
      if (hotItems.length > 0) ui.toast(formatActionError('热点榜刷新失败', e), 'danger');
    } finally {
      if (mine === hotSeq) hotLoading = false;
    }
  }

  function openTopic(topic: HotTopicItem) {
    workspace.openHotTopic({
      name: topic.topic_name,
      topicId: topic.topic_id,
      rank: topic.rank,
      desc: topic.topic_desc,
      coverUrl: topic.cover_url,
      discussNum: topic.discuss_num,
      heatScore: topic.heat_score,
      tag: topic.tag,
    });
  }

  function mergeFreshOnTop(fresh: PersonalizedFeedPage, prevItems: PersonalizedFeedItem[]) {
    const next = mergeFreshFeedItems(fresh, prevItems);
    items = next.items;
    lastSeenBoundaryTid = next.lastSeenBoundaryTid;
    swrCache.setPersonalizedFeed(next.cached);
  }

  function applyPendingFreshFeed() {
    if (!pendingFreshFeed) return;
    mergeFreshOnTop(pendingFreshFeed, items);
    page = pendingFreshFeed.page || 1;
    hasMore = true;
    emptyAppendStreak = 0;
    pendingFreshFeed = null;
    scroller?.scrollTo({ top: 0, behavior: 'smooth' });
  }

  async function loadFeed(opts: { nextPage?: number; refresh?: boolean } = {}) {
    const nextPage = opts.nextPage ?? 1;
    const isRefresh = Boolean(opts.refresh);

    if (nextPage === 1 && !isRefresh) {
      const cached = swrCache.getPersonalizedFeed();
      if (cached && cached.items.length > 0) {
        items = cached.items;
        page = cached.page || 1;
        hasMore = cached.has_more;
        loaded = true;
        if (swrCache.isFreshPersonalizedFeed(FEED_FRESH_MS)) {
          loading = false;
          refreshing = false;
          return;
        }
      }
    }

    const mine = ++seq;
    error = null;

    if (nextPage === 1) {
      loading = items.length === 0 && !isRefresh;
      refreshing = isRefresh || items.length > 0;
    } else {
      loadingMore = true;
    }

    try {
      const res = await fetchFeed({
        load_type: nextPage === 1 ? 1 : 2,
        pn: nextPage,
        refresh: isRefresh || undefined,
      });
      if (mine !== seq) return;
      if (nextPage === 1) {
        const scrollTop = scroller?.scrollTop ?? 0;
        const scrolledDeep = items.length > 0 && !isRefresh && (scrollTop >= 120 || page > 1);
        const topChanged = items.length > 0 && res.items.length > 0 && res.items[0].tid !== items[0].tid;

        if (scrolledDeep && topChanged) {
          pendingFreshFeed = res;
          swrCache.setPersonalizedFeed(res);
        } else {
          mergeFreshOnTop(res, items);
          pendingFreshFeed = null;
          page = res.page || nextPage;
          hasMore = true;
          emptyAppendStreak = 0;
          if (isRefresh) scroller?.scrollTo({ top: 0, behavior: 'smooth' });
        }
      } else {
        const seen = new Set(items.map((x) => x.tid));
        let freshBatch = res.items.filter((x) => !seen.has(x.tid));
        if (freshBatch.length === 0) {
          // 推荐流分页偶发重复时，静默再拉一轮新推荐直接追加到当前页面下方
          const fallback = await fetchFeed({ load_type: 1, pn: 1, refresh: true });
          if (mine !== seq) return;
          freshBatch = fallback.items.filter((x) => !seen.has(x.tid));
        }
        if (freshBatch.length > 0) {
          const merged = [...items, ...freshBatch].slice(0, 180);
          items = merged;
          page = res.page || nextPage;
          hasMore = true;
          emptyAppendStreak = 0;
          swrCache.setPersonalizedFeed({ ...res, items: merged.slice(0, 90), has_more: true });
        } else {
          emptyAppendStreak += 1;
          hasMore = emptyAppendStreak < 2;
        }
      }
      loaded = true;
    } catch (e) {
      if (mine !== seq) return;
      error = errorText(e);
      if (isRefresh && items.length > 0) ui.toast(formatActionError('推荐刷新失败', e), 'danger');
    } finally {
      if (mine === seq) {
        loading = false;
        refreshing = false;
        loadingMore = false;
        if (nextPage === 1) autoFillRounds = 0;
        if (activeTab === 'recommend' && hasMore && items.length > 0 && autoFillRounds < 3) {
          void tick().then(() => {
            if (mine !== seq || !scroller || loading || loadingMore || refreshing || !hasMore || activeTab !== 'recommend') return;
            if (scroller.scrollHeight <= scroller.clientHeight + 80) {
              autoFillRounds += 1;
              void loadFeed({ nextPage: page + 1 });
            }
          });
        }
      }
    }
  }

  function handleLoadMore() {
    emptyAppendStreak = 0;
    hasMore = true;
    void loadFeed({ nextPage: page + 1 });
  }

  function goToForumsHub() {
    if (ui.mobile) workspace.openPage('forums');
    else workspace.homeTab = 'forums';
  }

  $effect(() => {
    if (activeTab !== 'hot') return;
    untrack(() => {
      if (!hotLoading && !swrCache.isFreshHotTopics(HOT_STALE_MS)) void loadHot();
    });
  });

  $effect(() => {
    const top = scrollTops[activeTab];
    untrack(() => {
      void tick().then(() => scroller?.scrollTo(0, top));
    });
  });

  $effect(() => {
    const sentinel = bottomSentinel;
    const root = scroller;
    if (activeTab !== 'recommend' || !sentinel || !root) return;
    const observer = new IntersectionObserver(
      (entries) => {
        if (
          entries.some((entry) => entry.isIntersecting) &&
          loaded &&
          !loading &&
          !loadingMore &&
          !refreshing &&
          items.length > 0 &&
          hasMore
        ) {
          void loadFeed({ nextPage: page + 1 });
        }
      },
      { root, rootMargin: '280px 0px' },
    );
    observer.observe(sentinel);
    return () => observer.disconnect();
  });

  $effect(() => {
    // 账号列表还没回来时先按上次的账号取；等确认还是同一个人，就不再重复请求
    const owner = data.accounts.loaded ? (account?.id ?? 'guest') : untrack(() => swrCache.scope);
    untrack(() => {
      if (owner === feedOwner) return;
      if (feedOwner !== null) {
        items = [];
        loaded = false;
      }
      feedOwner = owner;
      swrCache.setScope(owner);
      void loadFeed({ nextPage: 1 });
    });
  });
</script>

{#snippet feedCard(item: PersonalizedFeedItem, options: FeedCardOptions = {})}
  <HomeFeedCard
    {item}
    {options}
    onOpenForum={openCardForum}
    onOpenThread={openCardThread}
    onPrefetchThread={prefetchCardThread}
  />
{/snippet}

<PullToRefresh
  bind:scroller
  class="@container scroll-y h-full bg-bg"
  onscroll={() => scroller && (scrollTops[activeTab] = scroller.scrollTop)}
  onRefresh={refreshActive}
>
  <div class="mx-auto min-h-full max-w-[980px] px-5 pb-8 max-md:px-0 max-md:pb-[calc(5.5rem+env(safe-area-inset-bottom,0px))]">
    <HomeToolbar {activeTab} onSelectTab={selectTab} />

    {#if activeTab === 'forums'}
      <LazyView loader={loadForumsHub} />
    {:else if activeTab === 'hot'}
      <HomeHotTopicsStrip
        items={hotItems}
        loading={hotLoading}
        loaded={hotLoaded}
        error={hotError}
        onSelect={openTopic}
        onRetry={() => void loadHot(true)}
      />
    {:else}
      <HomeRecommendFeed
        {items}
        {loading}
        {loadingMore}
        {loaded}
        {hasMore}
        {error}
        hasAccount={Boolean(account)}
        hasPendingFresh={Boolean(pendingFreshFeed)}
        {lastSeenBoundaryTid}
        bind:bottomSentinel
        onApplyPendingFresh={applyPendingFreshFeed}
        onRefresh={() => void loadFeed({ nextPage: 1, refresh: true })}
        onLoadMore={handleLoadMore}
        onHideItem={hideItem}
        onGoToForumsHub={goToForumsHub}
        onOpenForum={openCardForum}
        onOpenThread={openCardThread}
        onPrefetchThread={prefetchCardThread}
      />
    {/if}
  </div>
</PullToRefresh>
