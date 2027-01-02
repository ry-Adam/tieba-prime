<script lang="ts">
  import { tick, untrack } from 'svelte';
  import Bookmark from 'lucide-svelte/icons/bookmark';
  import Download from 'lucide-svelte/icons/download';
  import Globe from 'lucide-svelte/icons/globe';
  import Link from 'lucide-svelte/icons/link';
  import RefreshCw from 'lucide-svelte/icons/refresh-cw';
  import Search from 'lucide-svelte/icons/search';
  import Type from 'lucide-svelte/icons/type';
  import { copyText, openWebUrl, webUrl } from '$lib/actions';
  import { ApiError, api, errorText, type ThreadPostSort } from '$lib/api';
  import { threadMenu } from '$lib/components/browse/content-menu';
  import FloorCommentsSheet from '$lib/components/browse/FloorCommentsSheet.svelte';
  import ReplyComposerSheet from '$lib/components/browse/ReplyComposerSheet.svelte';
  import LazyView from '$lib/components/shell/LazyView.svelte';
  import { ThreadBookmarkController } from '$lib/components/thread/thread-bookmark.svelte';
  import ThreadHeader from '$lib/components/thread/ThreadHeader.svelte';
  import ThreadOpSection from '$lib/components/thread/ThreadOpSection.svelte';
  import ThreadPostList from '$lib/components/thread/ThreadPostList.svelte';
  import ThreadRepliesBar from '$lib/components/thread/ThreadRepliesBar.svelte';
  import ThreadReplyBar from '$lib/components/thread/ThreadReplyBar.svelte';
  import {
    filterAndSortPosts,
    FLOORS_PER_PAGE,
    isEditable,
    isValidArchivedThread,
    type OfflineSnapshotMeta,
    watchScrollMoved,
  } from '$lib/components/thread/thread-helpers';
  import { ThreadReplyController } from '$lib/components/thread/thread-reply.svelte';
  import { resolveOpDisplay } from '$lib/components/thread/thread-seed';
  import { openMenu } from '$lib/components/ui/Menu.svelte';
  import PullToRefresh from '$lib/components/ui/PullToRefresh.svelte';
  import State from '$lib/components/ui/State.svelte';
  import { agree } from '$lib/stores/agree.svelte';
  import { browse } from '$lib/stores/browse.svelte';
  import { data } from '$lib/stores/data.svelte';
  import { readingPrefs } from '$lib/stores/prefs.svelte';
  import { swrCache } from '$lib/stores/swr-cache';
  import { ui, type MenuItem } from '$lib/stores/ui.svelte';
  import { workspace, type ThreadTab } from '$lib/stores/workspace.svelte';
  import type { PostItem, ThreadDetail } from '$lib/types';
  import { dedupeBy } from '$lib/utils/dedupe';
  import { isImeComposing } from '$lib/utils/keyboard';

  const loadExportModal = () => import('$lib/components/browse/ThreadExportModal.svelte');
  const loadDraftReplyModal = () => import('$lib/components/browse/DraftReplyModal.svelte');

  let { tab }: { tab: ThreadTab } = $props();

  let detail = $state<ThreadDetail | null>(null);
  let opPost = $state<PostItem | null>(null);
  let lastTid = -1;
  let page = $state(1);
  let firstLoadedPage = $state(1);
  let lastLoadedPage = $state(1);
  let lzOnly = $state(false);
  let fullReplyNum = $state<number | null>(null);
  let sort = $state<ThreadPostSort>('asc');
  let loading = $state(false);
  let loadingMore = $state(false);
  let loadingEarlier = $state(false);
  let loadMoreError = $state<string | null>(null);
  let refreshing = $state(false);
  let error = $state<string | null>(null);
  let targetPid = $state<number | null>(null);
  let targetCid = $state<number | null>(null);
  let scroller = $state<HTMLElement>();
  let repliesEl = $state<HTMLElement>();
  let repliesAnchor = $state<HTMLElement>();
  let showBackTop = $state(false);
  let exportOpen = $state(false);
  let draftOpen = $state(false);
  let readingMenuOpen = $state(false);
  let readingMenuEl = $state<HTMLElement>();
  let offlineSnapshot = $state<OfflineSnapshotMeta | null>(null);
  let syncingArchive = $state(false);
  let searchOpen = $state(false);
  let searchQuery = $state('');
  let searchInput = $state<HTMLInputElement>();
  let shownKey = $state('');
  let wantKey = $state('');
  let seq = 0;

  const thread = $derived(detail?.thread);
  const resolvedAccountId = $derived(
    tab.accountId && data.accounts.value.some((a) => a.id === tab.accountId) ? tab.accountId : data.defaultAccount?.id,
  );
  const opView = $derived(
    resolveOpDisplay({ tid: tab.tid, tabFid: tab.fid, tabTitle: tab.title, detail, opPost, fullReplyNum }),
  );
  const opAgreed = $derived(agree.isAgreed(tab.tid, resolvedAccountId));
  const opAgreeCount = $derived(
    agree.countOf(tab.tid, thread && thread.agree_num > 0 ? thread.agree_num : (opPost?.agree_num || opView.seedAgreeNum), resolvedAccountId),
  );
  const posts = $derived.by(() => {
    const raw = dedupeBy(detail?.posts ?? [], (p) => p.pid);
    const list = opPost ? raw.filter((p) => p.floor !== 1) : raw;
    return filterAndSortPosts(list, { sort, searchQuery });
  });

  const bookmarks = new ThreadBookmarkController(
    () => tab.tid,
    () => detail,
    () => page,
    () => scroller,
  );
  const replies = new ThreadReplyController({
    getTid: () => tab.tid,
    getTabFid: () => tab.fid,
    getDetail: () => detail,
    setDetail: (next) => (detail = next),
    setOpPost: (next) => (opPost = next),
    getPage: () => page,
    getLzOnly: () => lzOnly,
    getSort: () => sort,
    getSeq: () => seq,
    getSeedFname: () => opView.seedFname,
    getAccountId: () => resolvedAccountId,
  });

  $effect(() => {
    const t = detail?.thread;
    if (t && t.fid && t.fname) workspace.setThreadForum(tab.id, t.fid, t.fname);
  });

  $effect(() => {
    const tid = tab.tid;
    if (tid === lastTid) return;
    lastTid = tid;
    bookmarks.reset();
    offlineSnapshot = null;
    replies.resetForTid();
    opPost = swrCache.getThread(tid, 1, false)?.posts.find((p) => p.floor === 1) ?? null;
  });

  $effect(() => () => bookmarks.clearTimer());

  const viewKey = (at: number) => `${tab.tid}:${at}:${lzOnly}:${sort}`;

  function applyFlagPatch(patch: Partial<Pick<ThreadDetail['thread'], 'is_good' | 'is_top'>>) {
    if (!detail) return;
    detail = { ...detail, thread: { ...detail.thread, ...patch } };
    swrCache.patchThreadSummary(detail.thread.fid, detail.thread.tid, patch);
  }

  async function jumpToFloor(floor: number) {
    if (!detail) return;
    const local = detail.posts.find((p) => p.floor === floor);
    if (local) {
      targetPid = local.pid;
      await tick();
      scroller?.querySelector(`[data-pid="${local.pid}"]`)?.scrollIntoView({ behavior: 'smooth', block: 'center' });
      return;
    }
    if (sort !== 'asc') sort = 'asc';
    await load(Math.max(1, Math.ceil(floor / FLOORS_PER_PAGE)), false);
    const loaded = detail?.posts.find((p) => p.floor === floor);
    if (loaded) {
      targetPid = loaded.pid;
      await tick();
      scroller?.querySelector(`[data-pid="${loaded.pid}"]`)?.scrollIntoView({ behavior: 'smooth', block: 'center' });
    }
  }

  async function load(next: number, top = true, locatePid?: number) {
    const mine = ++seq;
    let painted = false;
    // 等网络期间读者自己滚动过，回包后就保持当前位置，不再回顶
    const scrollMoved = watchScrollMoved(() => scroller);
    wantKey = viewKey(next);
    if (!locatePid && sort === 'asc' && wantKey !== shownKey) {
      const cached = swrCache.getThread(tab.tid, next, lzOnly);
      if (cached) {
        detail = cached;
        const foundOp = cached.posts.find((p) => p.floor === 1);
        if (foundOp) opPost = foundOp;
        page = next;
        firstLoadedPage = next;
        lastLoadedPage = next;
        shownKey = wantKey;
        painted = true;
        if (top) void tick().then(() => mine === seq && scroller?.scrollTo(0, 0));
      }
    }
    if (!opPost) {
      const foundOp = swrCache.getThread(tab.tid, 1, false)?.posts.find((p) => p.floor === 1);
      if (foundOp) opPost = foundOp;
    }
    loading = !painted;
    loadingMore = false;
    loadingEarlier = false;
    loadMoreError = null;
    refreshing = painted;
    error = null;
    try {
      const result = await api.thread(tab.tid, { fid: tab.fid, page: next, lzOnly, sort, locatePid });
      if (mine !== seq) return;
      offlineSnapshot = null;
      // 必须在替换内容之前判断，否则新内容引起的滚动变化会被算成读者操作
      const toTop = top && !painted && !scrollMoved();
      if (!lzOnly) fullReplyNum = result.thread.reply_num;
      detail = result;
      const actualPage = result.page || next;
      page = actualPage;
      firstLoadedPage = actualPage;
      lastLoadedPage = actualPage;
      shownKey = wantKey = viewKey(page);
      tab.fid = result.thread.fid;
      if (result.thread.title) tab.title = result.thread.title;
      const foundOp = result.posts.find((p) => p.floor === 1);
      if (foundOp) opPost = foundOp;
      if (sort === 'asc') swrCache.setThread(tab.tid, page, lzOnly, result);
      readingPrefs.markRead(result.thread.tid);
      browse.visit(result.thread);
      void bookmarks.syncMeta(result.thread.tid);
      const topCommentFloors = result.posts.filter((p) => p.floor > 1 && p.sub_comment_num > 0).slice(0, 3);
      if (topCommentFloors.length) {
        queueMicrotask(() => {
          for (const floorPost of topCommentFloors) void swrCache.prefetchComments(result.thread.tid, floorPost.pid);
        });
      }
      await tick();
      if (toTop && mine === seq) scroller?.scrollTo(0, 0);
      return true;
    } catch (e) {
      if (mine !== seq) return false;
      offlineSnapshot = null;
      const isServerError = e instanceof ApiError && e.status >= 500;
      if (!locatePid && !isServerError) {
        try {
          const archived = await api.getArchivedThread(tab.tid, { page: next, lz_only: lzOnly });
          if (mine !== seq) return false;
          if (isValidArchivedThread(archived, tab.tid)) {
            const toTop = top && !painted && !scrollMoved();
            detail = archived.detail;
            const actualPage = archived.detail.page || next;
            page = actualPage;
            firstLoadedPage = actualPage;
            lastLoadedPage = actualPage;
            shownKey = wantKey = viewKey(page);
            tab.fid = archived.detail.thread.fid;
            if (archived.detail.thread.title) tab.title = archived.detail.thread.title;
            offlineSnapshot = {
              last_synced_at: archived.last_synced_at,
              last_synced_floor: archived.last_synced_floor,
              last_synced_page: archived.last_synced_page,
            };
            error = null;
            await tick();
            if (toTop && mine === seq) scroller?.scrollTo(0, 0);
            return true;
          }
        } catch {
          // 无本地存档，保持友好错误提示
        }
      }
      error = errorText(e);
      return false;
    } finally {
      if (mine === seq) {
        loading = false;
        refreshing = false;
      }
    }
  }

  function mergeThreadPosts(existing: PostItem[], incoming: PostItem[], prepend: boolean): PostItem[] {
    // eslint-disable-next-line svelte/prefer-svelte-reactivity -- local lookup Map inside pure helper
    const incomingByPid = new Map<number, PostItem>();
    for (const p of incoming) {
      if (p.pid > 0) incomingByPid.set(p.pid, p);
    }
    if (prepend) {
      // eslint-disable-next-line svelte/prefer-svelte-reactivity -- local dedupe Set inside pure helper
      const seen = new Set<number>();
      const out: PostItem[] = [];
      for (const p of incoming) {
        if (p.pid > 0) seen.add(p.pid);
        out.push(p);
      }
      for (const p of existing) {
        if (p.pid > 0 && seen.has(p.pid)) continue;
        out.push(p);
      }
      return out;
    }
    // eslint-disable-next-line svelte/prefer-svelte-reactivity -- local dedupe Set inside pure helper
    const existingPids = new Set<number>();
    const out = existing.map((p) => {
      if (p.pid > 0) {
        existingPids.add(p.pid);
        const updated = incomingByPid.get(p.pid);
        if (updated) return updated;
      }
      return p;
    });
    for (const p of incoming) {
      if (p.pid > 0 && existingPids.has(p.pid)) continue;
      if (p.pid > 0) existingPids.add(p.pid);
      out.push(p);
    }
    return out;
  }

  async function loadMore() {
    if (!detail || loading || loadingMore || !detail.has_more) return;
    const baseSeq = seq;
    const nextPage = lastLoadedPage + 1;
    loadingMore = true;
    loadMoreError = null;
    try {
      let nextDetail: ThreadDetail | null = null;
      if (offlineSnapshot) {
        const archived = await api.getArchivedThread(tab.tid, { page: nextPage, lz_only: lzOnly });
        if (isValidArchivedThread(archived, tab.tid)) {
          nextDetail = archived.detail;
        }
      } else {
        nextDetail = await api.thread(tab.tid, { fid: tab.fid, page: nextPage, lzOnly, sort });
      }
      if (baseSeq !== seq || !detail || !nextDetail) return;
      const merged = mergeThreadPosts(detail.posts, nextDetail.posts, false);
      const addedNew = merged.length > detail.posts.length;
      const actualPage = nextDetail.page || nextPage;
      const nextHasMore = Boolean(nextDetail.has_more) && (addedNew || actualPage < nextDetail.total_pages);
      if (sort === 'asc' && !offlineSnapshot) {
        swrCache.setThread(tab.tid, actualPage, lzOnly, nextDetail);
      }
      detail = {
        ...detail,
        ...nextDetail,
        posts: merged,
        page: actualPage,
        has_more: nextHasMore,
      };
      lastLoadedPage = actualPage;
      page = actualPage;
      const topCommentFloors = nextDetail.posts.filter((p) => p.floor > 1 && p.sub_comment_num > 0).slice(0, 3);
      if (topCommentFloors.length && !offlineSnapshot) {
        queueMicrotask(() => {
          for (const floorPost of topCommentFloors) void swrCache.prefetchComments(nextDetail!.thread.tid, floorPost.pid);
        });
      }
    } catch (e) {
      if (baseSeq !== seq) return;
      loadMoreError = errorText(e);
    } finally {
      if (baseSeq === seq) {
        loadingMore = false;
      }
    }
  }

  async function loadEarlier() {
    if (!detail || loading || loadingEarlier || firstLoadedPage <= 1) return;
    const baseSeq = seq;
    const prevPage = firstLoadedPage - 1;
    loadingEarlier = true;
    const prevHeight = scroller?.scrollHeight ?? 0;
    const prevScrollTop = scroller?.scrollTop ?? 0;
    try {
      let prevDetail: ThreadDetail | null = null;
      if (offlineSnapshot) {
        const archived = await api.getArchivedThread(tab.tid, { page: prevPage, lz_only: lzOnly });
        if (isValidArchivedThread(archived, tab.tid)) {
          prevDetail = archived.detail;
        }
      } else {
        prevDetail = await api.thread(tab.tid, { fid: tab.fid, page: prevPage, lzOnly, sort });
      }
      if (baseSeq !== seq || !detail || !prevDetail) return;
      const merged = mergeThreadPosts(detail.posts, prevDetail.posts, true);
      const foundOp = prevDetail.posts.find((p) => p.floor === 1);
      if (foundOp) opPost = foundOp;
      detail = {
        ...detail,
        posts: merged,
      };
      firstLoadedPage = prevDetail.page || prevPage;
      await tick();
      if (scroller) {
        const delta = scroller.scrollHeight - prevHeight;
        if (delta > 0) scroller.scrollTop = prevScrollTop + delta;
      }
    } catch (e) {
      if (baseSeq !== seq) return;
      ui.toast(`加载更早楼层失败：${errorText(e)}`, 'danger');
    } finally {
      if (baseSeq === seq) {
        loadingEarlier = false;
      }
    }
  }

  async function syncArchiveNow() {
    if (!detail || syncingArchive) return;
    syncingArchive = true;
    try {
      const res = await api.syncArchivedThread(detail.thread.tid, { max_pages: 5, include_comments: true });
      ui.toast(res.added_posts > 0 ? `增量同步完成：新增 ${res.added_posts} 楼` : '本地存档已是最新，无新增楼层', res.added_posts > 0 ? 'success' : 'info');
      if (res.warnings.length) ui.toast(res.warnings[0], 'info');
      if (offlineSnapshot) void load(page, false);
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      syncingArchive = false;
    }
  }

  async function jump(pid: number, floor?: number, cid?: number) {
    targetPid = pid;
    targetCid = cid ?? null;
    const find = () =>
      scroller?.querySelector(`article[data-pid="${pid}"], [data-pid="${pid}"]`) ??
      (cid ? scroller?.querySelector(`[data-cid="${cid}"]`)?.closest('article[data-pid], [data-pid]') ?? null : null);
    if (!find()) {
      lzOnly = false;
      if (sort !== 'asc') sort = 'asc';
      if (!(await load(floor ? Math.ceil(floor / FLOORS_PER_PAGE) : 1, false, floor == null ? pid : undefined))) return;
    }
    await tick();
    let node = find();
    if (!node && cid && floor == null && (await load(1, false, cid))) {
      await tick();
      node =
        scroller?.querySelector(`article[data-pid="${cid}"], [data-pid="${cid}"]`) ??
        scroller?.querySelector(`[data-cid="${cid}"]`)?.closest('article[data-pid], [data-pid]') ??
        null;
    }
    if (node) {
      node.scrollIntoView({ block: 'center', behavior: 'smooth' });
      if (cid) {
        const hostPid = Number(node.getAttribute('data-pid'));
        const matchedPost =
          detail?.posts.find((p) => p.pid === hostPid) ??
          detail?.posts.find((p) => p.comments.some((c) => c.cid === cid)) ??
          detail?.posts.find((p) => p.pid === pid);
        if (matchedPost && (matchedPost.sub_comment_num > 0 || matchedPost.comments.length > 0)) {
          replies.commentsSheetPost = matchedPost;
        }
      }
    } else ui.toast('没有定位到那一楼，可能已被删除或在其他页');
  }

  // 收成字符串：标签对象的其他字段更新时不重新加载、不动滚动位置
  const navKey = $derived(`${tab.tid}:${tab.jump}:${tab.seeLz}:${tab.cid}`);
  $effect(() => {
    void navKey;
    untrack(() => {
      if (tab.seeLz !== undefined) lzOnly = tab.seeLz;
      if (tab.pid || tab.cid) {
        void jump(tab.pid ?? tab.cid!, tab.floor, tab.cid);
      } else {
        void load(1);
      }
    });
  });

  $effect(() => {
    if (!tab.focusReplies || detail?.thread.tid !== tab.tid) return;
    untrack(() => {
      tab.focusReplies = undefined;
      const empty = !detail?.thread.reply_num && !detail?.posts.some((p) => p.floor > 1);
      void tick().then(() =>
        requestAnimationFrame(() => {
          repliesAnchor?.scrollIntoView({ block: 'start' });
          if (empty && resolvedAccountId) replies.openReply({ mode: 'thread' });
        }),
      );
    });
  });

  const removePost = (pid: number) => detail && (detail.posts = detail.posts.filter((p) => p.pid !== pid));
  const closeTab = () => workspace.close(tab.id);
  const onScroll = () => scroller && (showBackTop = scroller.scrollTop > scroller.clientHeight * 2);
  const openHeaderForum = () => {
    swrCache.seedForumPreview({ fid: opView.headerFid, fname: opView.headerFname, avatar_url: opView.forumAvatar });
    workspace.openForum(opView.headerFid, opView.headerFname);
  };
  const openSearch = () => {
    readingMenuOpen = false;
    searchOpen = true;
    void tick().then(() => searchInput?.focus());
  };
  const closeSearch = () => {
    searchOpen = false;
    searchQuery = '';
  };

  function opActionAgree() {
    if (!thread) return;
    void agree.toggle({
      tid: thread.tid,
      fid: thread.fid,
      agreeNum: thread.agree_num > 0 ? thread.agree_num : (opPost?.agree_num ?? 0),
      pid: opPost?.pid ?? 0,
      accountId: resolvedAccountId,
    });
  }

  function openMoreMenu(event: MouseEvent) {
    readingMenuOpen = false;
    const current = thread;
    const url = webUrl.thread(current?.tid ?? tab.tid);
    const items: MenuItem[] = [
      ...(current ? [{ label: '帖内搜索', icon: Search, run: openSearch }] : []),
      { label: '阅读设置', hint: '字号 · 行距 · 归属地', icon: Type, run: () => (readingMenuOpen = true) },
      ...(current ? [{ label: '离线存档 / 导出帖子', icon: Download, run: () => (exportOpen = true) }] : []),
      { label: '复制帖子链接', icon: Link, run: () => void copyText(url, '已复制帖子链接') },
      { label: '在贴吧网页版打开', icon: Globe, run: () => openWebUrl(url, resolvedAccountId, current?.title || opView.seedTitle) },
    ];
    if (current) {
      const [head, ...tail] = threadMenu(current, closeTab, detail, applyFlagPatch).filter(
        (item) => item.label !== '复制帖子链接' && item.label !== '在贴吧网页版打开' && item.label !== '用网页打开',
      );
      items.push(
        { label: bookmarks.isSaved ? '取消收藏' : '收藏帖子', icon: Bookmark, separated: true, run: () => void bookmarks.toggle() },
        { label: syncingArchive ? '正在同步新楼层…' : '增量同步新楼层', icon: RefreshCw, disabled: syncingArchive, run: () => void syncArchiveNow() },
        ...(head ? [{ ...head, separated: true }, ...tail] : []),
      );
    }
    openMenu(event, items);
  }

  $effect(() => {
    if (workspace.activeId !== tab.id) readingMenuOpen = false;
  });
  $effect(() => {
    if (!ui.mobile || !searchOpen || !detail || ui.drawerOpen || workspace.activeId !== tab.id) return;
    return untrack(() => ui.pushLayer('thread-search', closeSearch));
  });
  $effect(() => {
    if (!readingMenuOpen) return;
    return untrack(() => ui.pushLayer('reading-prefs', () => (readingMenuOpen = false)));
  });

  function onWindowPointerDown(event: PointerEvent) {
    if (!readingMenuOpen) return;
    if (readingMenuEl && event.target instanceof Node && readingMenuEl.contains(event.target)) return;
    readingMenuOpen = false;
  }

  function onKeydown(event: KeyboardEvent) {
    if (workspace.activeId !== tab.id) return;
    if (event.key === 'Escape' && readingMenuOpen) {
      event.preventDefault();
      readingMenuOpen = false;
      return;
    }
    if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === 'f') {
      if (ui.hasLayer) return;
      event.preventDefault();
      openSearch();
      return;
    }
    if (event.key === 'Escape' && searchOpen) {
      if (ui.hasLayer) return;
      closeSearch();
      return;
    }
    if (ui.hasLayer || isImeComposing(event) || event.metaKey || event.ctrlKey || event.altKey || event.shiftKey) return;
    if (isEditable(event.target)) return;
    if (event.key === '/' && !searchOpen) {
      event.preventDefault();
      openSearch();
    } else if (event.key === 'r' || event.key === 'R') {
      event.preventDefault();
      void load(1, false);
    }
  }
</script>

<svelte:window onkeydown={onKeydown} onpointerdown={onWindowPointerDown} />

<div class="@container relative flex h-full flex-col bg-bg max-md:bg-panel">
  <ThreadHeader
    active={workspace.activeId === tab.id}
    headerFid={opView.headerFid}
    headerFname={opView.headerFname}
    forumAvatar={opView.forumAvatar}
    title={thread?.title || opView.seedTitle}
    {readingMenuOpen}
    bind:readingMenuEl
    {searchOpen}
    hasDetail={Boolean(detail)}
    {searchQuery}
    bind:searchInput
    matchCount={posts.length}
    onOpenHeaderForum={openHeaderForum}
    onOpenMoreMenu={openMoreMenu}
    onSearchQueryChange={(v) => (searchQuery = v)}
    onSearchInput={() => {
      if (searchQuery.trim()) repliesAnchor?.scrollIntoView({ block: 'start' });
    }}
    onJumpFloor={(floorNum) => void jumpToFloor(floorNum)}
    onCloseSearch={closeSearch}
  />

  <PullToRefresh
    bind:scroller
    onscroll={() => { onScroll(); bookmarks.scheduleFloorSave(); }}
    class="scroll-y min-h-0 flex-1 scroll-pb-8"
    onRefresh={() => load(page, false)}
  >
    <div class="mx-auto min-h-full {readingPrefs.threadWidthClass} px-4 pt-4 pb-24 transition-[max-width] duration-200 max-md:max-w-none max-md:px-0 max-md:pt-0 max-md:pb-24">
      <div class="min-h-full overflow-x-clip rounded-xl border border-line bg-panel shadow-[0_1px_2px_rgb(20_32_56/0.03)] max-md:rounded-none max-md:border-x-0 max-md:border-t-0 max-md:shadow-none dark:shadow-none">
        {#if !detail && error}
          <State title="帖子加载失败" text={error} retry={() => load(page)} />
        {:else}
          <ThreadOpSection
            {thread}
            {opPost}
            opDisplayAuthor={opView.opDisplayAuthor}
            opDisplayTitle={opView.opDisplayTitle}
            opDisplayFname={opView.opDisplayFname}
            opDisplayFid={opView.opDisplayFid}
            opDisplayIsGood={opView.opDisplayIsGood}
            opDisplayIsTop={opView.opDisplayIsTop}
            opDisplayViewNum={opView.opDisplayViewNum}
            opDisplayReplyNum={opView.opDisplayReplyNum}
            opDisplayTime={opView.opDisplayTime}
            opDisplayText={opView.opDisplayText}
            opDisplayImages={opView.opDisplayImages}
            opVideos={opView.opVideos}
            forumAvatar={opView.forumAvatar}
            hasOfflineSnapshot={Boolean(offlineSnapshot)}
            resumeFloor={bookmarks.resumeFloor}
            {opAgreed}
            {opAgreeCount}
            onJumpResume={(floor) => void jumpToFloor(floor)}
            onDismissResume={() => (bookmarks.bannerDismissed = true)}
            onOpenHeaderForum={openHeaderForum}
            onCloseTab={closeTab}
            onShare={() => thread && void copyText(webUrl.thread(thread.tid), '已复制帖子链接')}
            onReply={() => replies.openReply({ mode: 'thread' })}
            onAgree={opActionAgree}
          />

          <div bind:this={repliesAnchor} class="h-1.5 border-t border-line/50 bg-sunken/70" aria-hidden="true"></div>

          <ThreadRepliesBar
            bind:repliesEl
            {offlineSnapshot}
            {loading}
            hasThread={Boolean(thread)}
            {lzOnly}
            {sort}
            opDisplayReplyNum={opView.opDisplayReplyNum}
            onRefresh={() => void load(page, false)}
            onSelectLzOnly={(v) => { lzOnly = v; void load(1); }}
            onSelectSort={(v) => { sort = v; void load(1); }}
          />

          <ThreadPostList
            {detail}
            {thread}
            {posts}
            {page}
            {firstLoadedPage}
            {loading}
            {loadingMore}
            {loadingEarlier}
            {loadMoreError}
            {error}
            staleView={(loading || refreshing) && wantKey !== shownKey}
            {searchQuery}
            {lzOnly}
            {targetPid}
            {targetCid}
            {scroller}
            agreedMap={replies.agreedMap}
            agreeBusyMap={replies.agreeBusyMap}
            commentRefreshSeq={replies.commentRefreshSeq}
            pendingReplyIds={replies.pendingReplyIds}
            agreeCountOf={(k, base) => replies.agreeCountOf(k, base)}
            onLoadPage={(p) => load(p)}
            onLoadMore={() => void loadMore()}
            onLoadEarlier={() => void loadEarlier()}
            onCloseTab={closeTab}
            onRemovePost={removePost}
            onToggleAgree={(p) => void replies.toggleAgree(String(p.pid), p.pid, false)}
            onReplyFloor={(p) => replies.openReplyFloor(p)}
            onReplyComment={(p, c) => replies.openReplyComment(p, c)}
            onDeletedComment={(pid, cid) => replies.markCommentDeleted(pid, cid)}
            onOpenComments={(p) => (replies.commentsSheetPost = p)}
          />
        {/if}
      </div>
    </div>
  </PullToRefresh>

  <ThreadReplyBar
    showBar={Boolean(thread || !error)}
    hasThread={Boolean(thread)}
    tid={thread?.tid ?? tab.tid}
    title={thread?.title || opView.seedTitle}
    {resolvedAccountId}
    replyBusy={replies.replyBusy}
    replyOpen={replies.replyOpen}
    sendingReplyPreview={replies.sendingReplyPreview}
    failedReply={replies.failedReply}
    replyNeedsCaptcha={replies.replyNeedsCaptcha}
    {lzOnly}
    opDisplayReplyNum={opView.opDisplayReplyNum}
    isSaved={bookmarks.isSaved}
    bookmarkBusy={bookmarks.busy}
    {showBackTop}
    onReply={() => replies.openReply({ mode: 'thread' })}
    onRetryFailed={(f) => void replies.submit(f.content, f.target)}
    onEditFailed={(f) => replies.openReply(f.target, f.content)}
    onDismissFailed={() => (replies.failedReply = null)}
    onDismissCaptcha={() => (replies.replyNeedsCaptcha = false)}
    onOpenDraft={() => (draftOpen = true)}
    onToggleLzOnly={() => { lzOnly = !lzOnly; void load(1); }}
    onJumpReplies={() => repliesEl?.scrollIntoView({ behavior: 'smooth', block: 'start' })}
    onToggleBookmark={() => void bookmarks.toggle()}
    onScrollTop={() => scroller?.scrollTo({ top: 0, behavior: 'smooth' })}
  />
</div>

{#if exportOpen && detail}
  <LazyView
    loader={loadExportModal}
    props={{ tid: detail.thread.tid, title: detail.thread.title || '（无标题）', onclose: () => (exportOpen = false) }}
    fallback="none"
  />
{/if}

{#if draftOpen && detail}
  <LazyView
    loader={loadDraftReplyModal}
    props={{
      tid: detail.thread.tid,
      fid: detail.thread.fid,
      fname: detail.thread.fname,
      title: detail.thread.title || '（无标题）',
      accountId: resolvedAccountId ?? null,
      onclose: () => (draftOpen = false),
      onPublished: () => void load(page, false),
    }}
    fallback="none"
  />
{/if}

<FloorCommentsSheet
  open={Boolean(replies.commentsSheetPost) && workspace.sideOf(tab.id) !== null}
  tid={thread?.tid ?? tab.tid}
  fid={thread?.fid ?? tab.fid ?? 0}
  {thread}
  post={replies.commentsSheetPost}
  {targetCid}
  isOp={Boolean(replies.commentsSheetPost && thread && replies.commentsSheetPost.author.portrait === thread.author.portrait)}
  opPortrait={thread?.author?.portrait ?? ''}
  agreedFloor={replies.commentsSheetPost ? Boolean(replies.agreedMap[String(replies.commentsSheetPost.pid)]) : false}
  floorAgreeCount={replies.commentsSheetPost ? replies.agreeCountOf(String(replies.commentsSheetPost.pid), replies.commentsSheetPost.agree_num) : 0}
  refreshTick={replies.commentsSheetPost ? (replies.commentRefreshSeq[replies.commentsSheetPost.pid] ?? 0) : 0}
  pendingIds={replies.pendingReplyIds}
  onclose={() => (replies.commentsSheetPost = null)}
  onAgreeFloor={(p) => void replies.toggleAgree(String(p.pid), p.pid, false)}
  onReplyFloor={(p) => replies.openReplyFloor(p)}
  onReplyComment={(p, c) => replies.openReplyComment(p, c)}
  onDeletedComment={(cid) => {
    const floor = replies.commentsSheetPost;
    if (floor) replies.markCommentDeleted(floor.pid, cid);
  }}
  onDeletedFloor={(pid) => {
    const floor = detail?.posts.find((p) => p.pid === pid) ?? replies.commentsSheetPost;
    if (floor?.floor === 1) closeTab();
    else removePost(pid);
  }}
  onOpenImages={(images, index) => (ui.lightbox = { images, index })}
/>

<ReplyComposerSheet
  open={replies.replyOpen}
  target={replies.replyTarget}
  busy={replies.replyBusy}
  initialText={replies.replyDrafts[replies.currentReplyKey] ?? ''}
  errorText={replies.replyError}
  ondraftchange={(text) => replies.setDraft(replies.currentReplyKey, text)}
  onclose={() => {
    replies.replyOpen = false;
    replies.replyError = null;
  }}
  onsubmit={(content) => replies.submit(content)}
/>
