<script lang="ts">
  import { onMount, untrack } from 'svelte';
  import { api, errorText } from '$lib/api';
  import SearchAllPane from '$lib/components/search/SearchAllPane.svelte';
  import SearchBarHeader from '$lib/components/search/SearchBarHeader.svelte';
  import SearchHistoryPanel from '$lib/components/search/SearchHistoryPanel.svelte';
  import SearchThreadsPane from '$lib/components/search/SearchThreadsPane.svelte';
  import SearchUsersForumsPane from '$lib/components/search/SearchUsersForumsPane.svelte';
  import {
    appendHistoryItem,
    fromForumPost,
    fromThreadHit,
    loadSearchHistory,
    normalizeForumKey,
    saveSearchHistory,
    sortUsersByMatch,
    type PostSort,
    type SearchPostRow,
    type SearchTab,
  } from '$lib/components/search/search-helpers';
  import { data } from '$lib/stores/data.svelte';
  import { swrCache } from '$lib/stores/swr-cache';
  import { ui } from '$lib/stores/ui.svelte';
  import { workspace } from '$lib/stores/workspace.svelte';
  import type { ForumSearchItem, UserSearchItem } from '$lib/types';
  import { formatActionError } from '$lib/utils/error';
  import { cleanRealUserName, forumTitle } from '$lib/utils/format';
  import { transitionSearchBuckets } from '$lib/utils/search-state';

  let inputEl = $state<HTMLInputElement | null>(null);
  let word = $state(data.searchQuery || '');
  let emptyHint = $state('');
  // 留空让首次挂载后的 $effect 感知预填词（如热议页「去全站搜索此话题」）并自动发起检索
  let activeQuery = $state('');
  let activeTab = $state<SearchTab>(
    data.searchInitialTab ?? (data.searchForumScope ? 'posts' : 'all'),
  );
  let history = $state<string[]>(loadSearchHistory(swrCache.scope));
  let historyScope = swrCache.scope;

  $effect(() => {
    const off = swrCache.onScopeChange((nextScope) => {
      if (nextScope === historyScope) return;
      historyScope = nextScope;
      history = loadSearchHistory(nextScope);
    });
    return off;
  });

  // 贴子筛选
  let postSort = $state<PostSort>('time');
  let onlyThread = $state(true);

  // 独立并发状态（谁先回谁先显，互不阻塞）
  let forumItems = $state<ForumSearchItem[]>([]);
  let forumsLoading = $state(false);
  let forumsError = $state<string | null>(null);
  let forumsLoaded = $state(false);
  let followingMap = $state<Record<number, boolean>>({});
  let forumSeq = 0;

  let postItems = $state<SearchPostRow[]>([]);
  let postPage = $state(1);
  let postHasMore = $state(false);
  let postsLoading = $state(false);
  let postsLoadingMore = $state(false);
  let postsError = $state<string | null>(null);
  let postsLoaded = $state(false);
  let postSeq = 0;

  let userItems = $state<UserSearchItem[]>([]);
  let usersLoading = $state(false);
  let usersError = $state<string | null>(null);
  let usersLoaded = $state(false);
  let userSeq = 0;

  const scope = $derived(data.searchForumScope);
  const searched = $derived(activeQuery.length > 0);
  const normalizedTargetForum = $derived(activeQuery.replace(/吧$/, '').trim());
  const sortedUsers = $derived(sortUsersByMatch(userItems));
  const hasExactForum = $derived.by(() => {
    const target = normalizeForumKey(activeQuery);
    if (!target) return true;
    return forumItems.some((f) => normalizeForumKey(f.fname) === target);
  });

  const allLoading = $derived(forumsLoading && postsLoading && usersLoading);
  const allDone = $derived(forumsLoaded && postsLoaded && usersLoaded);
  const allEmpty = $derived(allDone && forumItems.length === 0 && postItems.length === 0 && sortedUsers.length === 0);

  function pushHistory(query: string) {
    const next = appendHistoryItem(history, query);
    if (next === history) return;
    history = next;
    saveSearchHistory(next, swrCache.scope);
  }

  function clearHistory() {
    history = [];
    saveSearchHistory([], swrCache.scope);
  }

  function applyBuckets(nextQuery: string, loading: boolean) {
    const next = transitionSearchBuckets(
      {
        forumSeq, postSeq, userSeq, activeQuery,
        forumItems, forumsLoading, forumsError, forumsLoaded,
        postItems, postPage, postHasMore, postsLoading, postsLoadingMore, postsError, postsLoaded,
        userItems, usersLoading, usersError, usersLoaded,
      },
      nextQuery,
      loading,
    );
    forumSeq = next.forumSeq;
    postSeq = next.postSeq;
    userSeq = next.userSeq;
    activeQuery = next.activeQuery;
    forumItems = next.forumItems;
    forumsLoading = next.forumsLoading;
    forumsError = next.forumsError;
    forumsLoaded = next.forumsLoaded;
    postItems = next.postItems;
    postPage = next.postPage;
    postHasMore = next.postHasMore;
    postsLoading = next.postsLoading;
    postsLoadingMore = next.postsLoadingMore;
    postsError = next.postsError;
    postsLoaded = next.postsLoaded;
    userItems = next.userItems;
    usersLoading = next.usersLoading;
    usersError = next.usersError;
    usersLoaded = next.usersLoaded;
  }

  function resetResults() {
    applyBuckets('', false);
  }

  async function fetchForums(q: string) {
    const mine = ++forumSeq;
    forumsLoading = true;
    forumsError = null;
    try {
      const res = await api.searchForums(q, data.defaultAccount?.id);
      if (mine !== forumSeq) return;
      forumItems = res.items;
      forumsLoaded = true;
    } catch (e) {
      if (mine !== forumSeq) return;
      forumsError = errorText(e);
      forumsLoaded = true;
    } finally {
      if (mine === forumSeq) forumsLoading = false;
    }
  }

  async function fetchPosts(q: string, nextPage = 1) {
    const mine = ++postSeq;
    if (nextPage === 1) {
      postItems = [];
      postPage = 1;
      postHasMore = false;
      postsLoaded = false;
      postsLoading = true;
      postsLoadingMore = false;
      postsError = null;
    } else {
      postsLoadingMore = true;
    }
    try {
      const curScope = data.searchForumScope;
      const useThreadApi = onlyThread && (!curScope || Boolean(curScope.fid));
      let mapped: SearchPostRow[] = [];
      let hasMore = false;
      let resolvedPage = nextPage;

      if (useThreadApi) {
        const res = await api.searchThreads({
          q,
          fid: curScope?.fid,
          sort: postSort === 'time' ? 'time_desc' : 'relevance',
          page: nextPage,
        });
        if (mine !== postSeq) return;
        mapped = res.items.map(fromThreadHit);
        hasMore = res.has_more;
        resolvedPage = res.page || nextPage;
      } else {
        const res = await api.searchPosts({
          word: q,
          fname: curScope?.fname,
          only_thread: onlyThread,
          page: nextPage,
          rn: 20,
        });
        if (mine !== postSeq) return;
        mapped = res.items.map(fromForumPost);
        if (postSort === 'time') mapped.sort((a, b) => b.create_time - a.create_time);
        hasMore = res.has_more;
        resolvedPage = res.page || nextPage;
      }

      if (nextPage === 1) {
        postItems = mapped;
      } else {
        const seen = new Set(postItems.map((it) => it.key));
        const combined = [...postItems, ...mapped.filter((it) => !seen.has(it.key))];
        postItems = !useThreadApi && postSort === 'time' ? combined.sort((a, b) => b.create_time - a.create_time) : combined;
      }
      postPage = resolvedPage;
      postHasMore = hasMore;
      postsLoaded = true;
    } catch (e) {
      if (mine !== postSeq) return;
      if (nextPage === 1) {
        postsError = errorText(e);
        postsLoaded = true;
      } else {
        ui.toast(formatActionError('加载更多失败', e), 'danger');
      }
    } finally {
      if (mine === postSeq) {
        postsLoading = false;
        postsLoadingMore = false;
      }
    }
  }

  async function fetchUsers(q: string) {
    const mine = ++userSeq;
    usersLoading = true;
    usersError = null;
    try {
      const res = await api.searchUsers(q);
      if (mine !== userSeq) return;
      userItems = res.items;
      usersLoaded = true;
    } catch (e) {
      if (mine !== userSeq) return;
      usersError = errorText(e);
      usersLoaded = true;
    } finally {
      if (mine === userSeq) usersLoading = false;
    }
  }

  function runAllSearch(rawQuery: string, opts?: { recordHistory?: boolean }) {
    const q = rawQuery.trim();
    if (!q) {
      resetResults();
      return;
    }
    emptyHint = '';
    applyBuckets(q, true);
    if (opts?.recordHistory !== false) pushHistory(q);
    void fetchForums(q);
    void fetchPosts(q, 1);
    void fetchUsers(q);
  }

  function submit(e: Event) {
    e.preventDefault();
    const q = (inputEl?.value ?? word).trim();
    word = q;
    data.searchQuery = q;
    if (!q) {
      resetResults();
      emptyHint = '请输入搜索关键词';
      inputEl?.focus();
      ui.toast('请输入搜索关键词', 'info');
      return;
    }
    runAllSearch(q, { recordHistory: true });
  }

  function clearInput() {
    word = '';
    emptyHint = '';
    data.searchQuery = '';
    resetResults();
    inputEl?.focus();
  }

  function searchFromHistory(item: string) {
    word = item;
    data.searchQuery = item;
    runAllSearch(item, { recordHistory: true });
  }

  function clearScope() {
    data.setSearchForumScope(null);
    if (activeQuery) void fetchPosts(activeQuery, 1);
  }

  function switchPostSort(next: PostSort) {
    if (postSort === next) return;
    postSort = next;
    if (activeQuery) void fetchPosts(activeQuery, 1);
  }

  function switchOnlyThread(next: boolean) {
    if (onlyThread === next) return;
    onlyThread = next;
    if (activeQuery) void fetchPosts(activeQuery, 1);
  }

  function selectTab(nextTab: SearchTab) {
    activeTab = nextTab;
    if (!activeQuery) return;
    if ((nextTab === 'users' || nextTab === 'all') && !usersLoaded && !usersLoading) void fetchUsers(activeQuery);
    if ((nextTab === 'forums' || nextTab === 'all') && !forumsLoaded && !forumsLoading) void fetchForums(activeQuery);
    if ((nextTab === 'posts' || nextTab === 'all') && !postsLoaded && !postsLoading) void fetchPosts(activeQuery, 1);
  }

  function openPost(item: SearchPostRow) {
    swrCache.seedThreadPreview({
      tid: item.tid,
      fid: item.fid || undefined,
      fname: item.fname || undefined,
      title: item.title || undefined,
      author_name: item.author_name || undefined,
      author_portrait: item.author_portrait || undefined,
      excerpt: item.content || undefined,
      reply_num: item.reply_num ?? undefined,
      create_time: item.create_time || undefined,
    });
    workspace.openThread({
      tid: item.tid,
      fid: item.fid || undefined,
      pid: item.pid ?? undefined,
      cid: item.cid ?? undefined,
      title: item.title,
    });
  }

  function openForum(item: ForumSearchItem) {
    swrCache.seedForumPreview({
      fid: item.fid,
      fname: item.fname,
      avatar_url: item.avatar_url || undefined,
      member_num: item.member_num || undefined,
      post_num: item.post_num || undefined,
      slogan: item.slogan || undefined,
    });
    workspace.openForum(item.fid, item.fname);
  }

  function openUser(item: UserSearchItem) {
    if (item.portrait) {
      data.seedUser({
        portrait: item.portrait,
        nick_name: item.nick_name,
        user_name: item.user_name,
        avatar_url: item.avatar_url,
        ip_location: item.ip_location,
      });
    }
    ui.openProfile(item.portrait || cleanRealUserName(item.user_name));
  }

  async function toggleFollow(e: MouseEvent, item: ForumSearchItem) {
    e.stopPropagation();
    const account = data.defaultAccount;
    if (!account) {
      ui.toast('请先登录账号后再关注贴吧', 'info');
      ui.openLogin();
      return;
    }
    if (followingMap[item.fid]) return;

    const prev = item.is_followed;
    const next = !prev;
    followingMap[item.fid] = true;
    forumItems = forumItems.map((f) => (f.fid === item.fid ? { ...f, is_followed: next } : f));

    try {
      const res = await api.setForumFollow(item.fid, {
        account_id: account.id,
        fname: item.fname,
        follow: next,
      });
      forumItems = forumItems.map((f) => (f.fid === item.fid ? { ...f, is_followed: res.followed } : f));
      ui.toast(res.message || (res.followed ? `已关注 ${forumTitle(item.fname)}` : '已取消关注'), 'success');
      void data.forums.load();
    } catch (err) {
      forumItems = forumItems.map((f) => (f.fid === item.fid ? { ...f, is_followed: prev } : f));
      ui.toast(formatActionError(next ? '关注失败' : '取消关注失败', err), 'danger');
    } finally {
      delete followingMap[item.fid];
    }
  }

  let handledFocusNonce = 0;

  function focusInputIfVisible() {
    if (typeof requestAnimationFrame === 'undefined') return;
    requestAnimationFrame(() => {
      if (workspace.sideOf('page:search')) inputEl?.focus();
    });
  }

  onMount(() => {
    focusInputIfVisible();
  });

  // 响应外部传入的新搜索词（例如点击 #话题#）、范围变化（例如从贴吧内点搜本吧）或「添加贴吧」直达搜吧
  let prevScopeName = data.searchForumScope?.fname ?? '';
  $effect(() => {
    const extQuery = data.searchQuery;
    const curScopeName = data.searchForumScope?.fname ?? '';
    const extInitialTab = data.searchInitialTab;
    const focusNonce = data.searchFocusNonce;
    untrack(() => {
      const nonceChanged = focusNonce !== handledFocusNonce;
      if (nonceChanged) handledFocusNonce = focusNonce;

      if (extInitialTab) {
        activeTab = extInitialTab;
        data.searchInitialTab = null;
        if (!extQuery.trim()) {
          word = '';
          emptyHint = '';
          resetResults();
        }
      } else if (curScopeName && curScopeName !== prevScopeName) {
        activeTab = 'posts';
        if (activeQuery) void fetchPosts(activeQuery, 1);
      }
      prevScopeName = curScopeName;

      const trimmed = extQuery.trim();
      if (trimmed && trimmed !== activeQuery) {
        if (!curScopeName && !extInitialTab) activeTab = 'all';
        word = trimmed;
        runAllSearch(trimmed, { recordHistory: true });
      } else if (nonceChanged) {
        focusInputIfVisible();
      }
    });
  });
</script>

<div class="scroll-y h-full bg-panel">
  <div class="mx-auto max-w-[820px] px-5 pt-4 pb-8 max-md:px-3.5 max-md:pt-3">
    <SearchBarHeader
      bind:inputEl
      bind:word
      {scope}
      {searched}
      {activeTab}
      forumsCount={forumsLoaded && forumItems.length > 0 ? forumItems.length : null}
      postsCount={postsLoaded && postItems.length > 0 ? postItems.length : null}
      usersCount={usersLoaded && sortedUsers.length > 0 ? sortedUsers.length : null}
      onSubmit={submit}
      onClearInput={clearInput}
      onClearScope={clearScope}
      onSelectTab={selectTab}
    />

    {#if emptyHint && !word.trim()}
      <p class="mt-2 px-1 text-xs text-accent-text" role="status" aria-live="polite" data-testid="search-empty-hint">
        {emptyHint}
      </p>
    {/if}

    {#if !searched}
      <SearchHistoryPanel {history} onSelect={searchFromHistory} onClear={clearHistory} />
    {:else if activeTab === 'all'}
      <SearchAllPane
        {activeQuery}
        {scope}
        {allLoading}
        {allEmpty}
        {forumItems}
        {forumsLoading}
        {postItems}
        {postsLoading}
        {sortedUsers}
        {usersLoading}
        {followingMap}
        onClearScope={clearScope}
        onSelectTab={selectTab}
        onOpenForum={openForum}
        onToggleFollow={(e, item) => void toggleFollow(e, item)}
        onOpenPost={openPost}
        onOpenUser={openUser}
      />
    {:else if activeTab === 'forums'}
      <SearchUsersForumsPane
        mode="forums"
        {activeQuery}
        forums={forumItems}
        {followingMap}
        {hasExactForum}
        {normalizedTargetForum}
        loading={forumsLoading}
        error={forumsError}
        onOpenForum={openForum}
        onToggleFollow={(e, item) => void toggleFollow(e, item)}
        onRetry={() => fetchForums(activeQuery)}
      />
    {:else if activeTab === 'posts'}
      <SearchThreadsPane
        items={postItems}
        {postSort}
        {onlyThread}
        {scope}
        loading={postsLoading}
        loadingMore={postsLoadingMore}
        loaded={postsLoaded}
        hasMore={postHasMore}
        error={postsError}
        onOpenPost={openPost}
        onSwitchPostSort={switchPostSort}
        onSwitchOnlyThread={switchOnlyThread}
        onClearScope={clearScope}
        onRetry={() => fetchPosts(activeQuery, 1)}
        onLoadMore={() => void fetchPosts(activeQuery, postPage + 1)}
      />
    {:else}
      <SearchUsersForumsPane
        mode="users"
        {activeQuery}
        users={sortedUsers}
        loading={usersLoading}
        error={usersError}
        onOpenUser={openUser}
        onRetry={() => fetchUsers(activeQuery)}
      />
    {/if}
  </div>
</div>
