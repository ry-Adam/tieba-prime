<script lang="ts">
  import { untrack } from 'svelte';
  import ArrowLeft from 'lucide-svelte/icons/arrow-left';
  import Bell from 'lucide-svelte/icons/bell';
  import MessageSquareMore from 'lucide-svelte/icons/message-square-more';
  import RefreshCw from 'lucide-svelte/icons/refresh-cw';
  import { openWebUrl } from '$lib/actions';
  import { api, errorText } from '$lib/api';
  import {
    CATEGORY,
    computeAppealsSig,
    isFeed,
    isKeywordIdentifyNotice,
    MessageFeed,
    noticeSeenKey,
    readSeen,
    readSeenAppealsSig,
    readSeenNotices,
    resolveNoticeForum,
    STALE_MS,
    timeAgoText,
    writeSeen,
    writeSeenAppealsSig,
    writeSeenNotices,
    type Category,
    type FeedKey,
    type Notice,
    type NoticeKey,
  } from '$lib/components/messages/messages-helpers.svelte';
  import MessagesMentionReplyList from '$lib/components/messages/MessagesMentionReplyList.svelte';
  import MessagesNoticeList, { type NoticeAction } from '$lib/components/messages/MessagesNoticeList.svelte';
  import MessagesSidebar from '$lib/components/messages/MessagesSidebar.svelte';
  import MessagesSocialList from '$lib/components/messages/MessagesSocialList.svelte';
  import PrivateMessagesPane from '$lib/components/messages/PrivateMessagesPane.svelte';
  import PullToRefresh from '$lib/components/ui/PullToRefresh.svelte';
  import { data } from '$lib/stores/data.svelte';
  import { swrCache } from '$lib/stores/swr-cache';
  import { ui } from '$lib/stores/ui.svelte';
  import { workspace } from '$lib/stores/workspace.svelte';
  import type { TiebaAgreeItem, TiebaMessageItem, UserSearchItem } from '$lib/types';
  import { forumTitle } from '$lib/utils/format';

  function messageFeed(tab: 'replies' | 'mentions') {
    return new MessageFeed<TiebaMessageItem>(
      (x) => x.id || `${x.thread_id}-${x.post_id}-${x.cid}-${x.created_at}`,
      async (accountId, page, force) => {
        const res =
          tab === 'replies'
            ? await api.messageReplies({ accountId, page, forceRefresh: force })
            : await api.messageMentions({ accountId, page, forceRefresh: force });
        if (page === 1) swrCache.setMessages(accountId, tab, res, accountId);
        return res;
      },
      (accountId) => swrCache.getMessages(accountId, tab),
    );
  }

  const agrees = new MessageFeed<TiebaAgreeItem>(
    (x) => x.id,
    async (accountId, page) => {
      const res = await api.getAgreeMessages(page);
      if (page === 1) swrCache.setAgreeMessages(accountId, res, accountId);
      return res;
    },
    (accountId) => swrCache.getAgreeMessages(accountId),
  );
  const replies = messageFeed('replies');
  const mentions = messageFeed('mentions');
  const fans = new MessageFeed<UserSearchItem>(
    (x) => x.portrait || x.user_name,
    async (accountId, page) => {
      const res = await api.fanMessages({ page, accountId });
      if (page === 1) swrCache.setFans(accountId, { ...res, page: 1 }, accountId);
      return res;
    },
    (accountId) => swrCache.getFans(accountId),
  );
  const feedByKey: Record<FeedKey, MessageFeed<unknown>> = {
    agree: agrees as unknown as MessageFeed<unknown>,
    replies: replies as unknown as MessageFeed<unknown>,
    mentions: mentions as unknown as MessageFeed<unknown>,
    fans: fans as unknown as MessageFeed<unknown>,
  };

  let notices = $state<Notice[]>([]);
  let noticesLoaded = $state(false);
  let noticesLoading = $state(false);
  let noticesError = $state<string | null>(null);
  let noticeSeq = 0;

  let selected = $state<Category | null>(null);
  let seen = $state<Record<string, string>>({});
  let seenNotices = $state<Record<NoticeKey, string[]>>({ official: [], bazhu: [], broadcast: [], feedback: [] });
  let seenAppealsSig = $state('');
  let loadedAccount = '';
  let enteredAt = 0;
  let refreshing = $state(false);

  const account = $derived(data.defaultAccount);
  const scope = $derived(account?.id || swrCache.scope || 'default');
  const summary = $derived(data.messageSummary);
  const noticesBusy = $derived(noticesLoading && notices.length === 0 && !noticesLoaded);

  function hydrateAccountState(id: string, curScope: string) {
    noticeSeq += 1;
    noticesLoading = false;
    noticesError = null;
    const cachedNotices = id && swrCache.scope === id ? swrCache.getNotices() : null;
    notices = cachedNotices?.items ?? [];
    noticesLoaded = cachedNotices !== null;
    agrees.reset();
    replies.reset();
    mentions.reset();
    fans.reset();
    if (id && swrCache.scope === id) {
      agrees.hydrate(id);
      replies.hydrate(id);
      mentions.hydrate(id);
      fans.hydrate(id);
    }
    seen = readSeen(curScope);
    seenNotices = readSeenNotices(curScope);
    seenAppealsSig = readSeenAppealsSig(curScope);
    loadedAccount = id;
  }

  // 首帧同步水合本地快照，避免重启或首次进入「消息」闪烁骨架屏
  {
    const initialId = data.defaultAccount?.id ?? '';
    const initialScope = initialId || swrCache.scope || 'default';
    if (initialId) hydrateAccountState(initialId, initialScope);
  }

  const noticesByCategory = $derived.by(() => {
    const groups: Record<NoticeKey, Notice[]> = { official: [], bazhu: [], broadcast: [], feedback: [] };
    for (const n of notices) {
      const key: NoticeKey =
        n.category === 'bazhu' ? 'bazhu' : n.category === 'broadcast' ? 'broadcast' : 'official';
      groups[key].push(n);
    }
    return groups;
  });

  const appealReminders = $derived(
    (data.moderationReminders?.forums ?? []).filter((f) => (f.pending_appeals ?? 0) > 0),
  );
  const currentAppealsSig = $derived(computeAppealsSig(appealReminders));
  const hasUnseenAppeals = $derived(Boolean(currentAppealsSig) && currentAppealsSig !== seenAppealsSig);

  const extraReminders = $derived.by(() => {
    const covered = new Set(
      noticesByCategory.bazhu.filter((n) => n.id.startsWith('local:') && n.fid > 0).map((n) => n.fid),
    );
    return appealReminders.filter((f) => !covered.has(f.fid));
  });

  const noticeUnreadCount = (key: NoticeKey): number => {
    const seenSet = new Set(seenNotices[key]);
    let count = noticesByCategory[key].filter((n) => !seenSet.has(noticeSeenKey(n))).length;
    if (key === 'bazhu' && hasUnseenAppeals) {
      const coveredFids = new Set(noticesByCategory.bazhu.filter((n) => n.id.startsWith('local:') && n.fid > 0).map((n) => n.fid));
      count += appealReminders.filter((f) => !coveredFids.has(f.fid)).reduce((sum, f) => sum + (f.pending_appeals ?? 0), 0);
    }
    return count;
  };

  const unreadFor = (key: Category): number => {
    if (key === 'agree') return seen.agree === '0' ? 0 : Math.max(0, summary.agree ?? 0);
    if (key === 'replies') return seen.replies === '0' ? 0 : Math.max(0, summary.reply_me ?? 0);
    if (key === 'mentions') return seen.mentions === '0' ? 0 : Math.max(0, summary.at_me ?? 0);
    if (key === 'fans') return seen.fans === '0' ? 0 : Math.max(0, summary.fans ?? 0);
    if (key === 'private') return Math.max(0, summary.private_msg ?? 0);
    return noticeUnreadCount(key);
  };

  const overviewKeys = $derived.by((): Category[] => {
    const list: Category[] = ['private', 'official'];
    if (
      noticesByCategory.bazhu.length > 0 ||
      (data.showModTools && (data.hasManagedForums || appealReminders.length > 0))
    ) {
      list.push('bazhu');
    }
    if (noticesByCategory.broadcast.length > 0) list.push('broadcast');
    if (noticesByCategory.feedback.length > 0) list.push('feedback');
    return list;
  });

  const visibleCategories = $derived<Category[]>(['agree', 'replies', 'mentions', 'fans', ...overviewKeys]);
  const totalUnread = $derived(visibleCategories.reduce((sum, key) => sum + unreadFor(key), 0));
  const privateUnread = $derived(Math.max(0, summary.private_msg ?? 0));

  const viewing = $derived<Category | null>(ui.mobile ? selected : (selected ?? 'official'));
  const current = $derived(viewing);
  const currentFeed = $derived(current && isFeed(current) ? feedByKey[current] : null);

  function markFeedSeen(key: FeedKey) {
    const field = key === 'agree' ? 'agree' : key === 'replies' ? 'reply_me' : key === 'mentions' ? 'at_me' : 'fans';
    if (seen[key] !== '0') {
      seen = { ...seen, [key]: '0' };
      writeSeen(scope, seen);
    }
    if (data.messageSummary[field] > 0) {
      const nextSummary = { ...data.messageSummary, [field]: 0 };
      data.messageSummary = nextSummary;
      swrCache.setMessageSummary(nextSummary, account?.id ?? swrCache.scope);
    }
  }

  function markNoticeSeen(key: NoticeKey) {
    const keys = noticesByCategory[key].map(noticeSeenKey);
    const merged = Array.from(new Set([...seenNotices[key], ...keys])).slice(-300);
    if (merged.length !== seenNotices[key].length) {
      seenNotices = { ...seenNotices, [key]: merged };
      writeSeenNotices(scope, seenNotices);
    }
    if (key === 'bazhu' && currentAppealsSig !== seenAppealsSig) {
      seenAppealsSig = currentAppealsSig;
      writeSeenAppealsSig(scope, seenAppealsSig);
    }
  }

  async function loadNotices(accountId: string, force = false) {
    const mine = ++noticeSeq;
    if (!force && !noticesLoaded && swrCache.scope === accountId) {
      const cached = swrCache.getNotices();
      if (cached) {
        notices = cached.items;
        noticesLoaded = true;
      }
    }
    noticesLoading = true;
    noticesError = null;
    try {
      const res = await api.officialNotices(accountId);
      if (mine !== noticeSeq) return;
      notices = res.items;
      noticesLoaded = true;
      swrCache.setNotices(res, accountId);
    } catch (e) {
      if (mine !== noticeSeq) return;
      noticesError = errorText(e);
    } finally {
      if (mine === noticeSeq) noticesLoading = false;
    }
  }

  async function refreshAll(force = false) {
    if (!account) return;
    refreshing = true;
    try {
      await Promise.all([
        data.loadMessageSummary({ forceRefresh: force }),
        agrees.load(account.id, 1, force),
        replies.load(account.id, 1, force),
        mentions.load(account.id, 1, force),
        fans.load(account.id, 1, force),
        loadNotices(account.id, force),
      ]);
    } finally {
      refreshing = false;
    }
  }

  let initialMountRefreshDone = false;
  $effect(() => {
    const id = account?.id ?? '';
    const curScope = scope;
    untrack(() => {
      if (id === loadedAccount) {
        if (id && !initialMountRefreshDone) {
          initialMountRefreshDone = true;
          enteredAt = Date.now();
          void refreshAll(false);
        }
        return;
      }
      hydrateAccountState(id, curScope);
      if (id) {
        initialMountRefreshDone = true;
        enteredAt = Date.now();
        void refreshAll(false);
      }
    });
  });

  $effect(() => {
    if (workspace.activeId !== 'page:messages' || !account) return;
    untrack(() => {
      if (Date.now() - enteredAt > STALE_MS) {
        enteredAt = Date.now();
        void refreshAll(false);
      }
    });
  });

  $effect(() => {
    const key = viewing;
    void scope;
    if (!key) return;
    untrack(() => {
      if (isFeed(key)) markFeedSeen(key);
      else if (key !== 'private') markNoticeSeen(key);
    });
  });

  $effect(() => {
    if (!ui.mobile || !selected || workspace.activeId !== 'page:messages') return;
    return untrack(() => ui.pushLayer('msg-detail', () => (selected = null)));
  });

  function openCategory(key: Category) {
    selected = key;
    if (isFeed(key)) {
      markFeedSeen(key);
      if (account && !feedByKey[key].loaded && !feedByKey[key].loading) {
        void feedByKey[key].load(account.id, 1, false);
      }
    } else if (key !== 'private') {
      markNoticeSeen(key);
    }
  }

  function openProfile(portrait: string, name: string, avatar = '') {
    const id = portrait || name;
    if (!id) return;
    if (portrait) data.seedUser({ portrait, nick_name: name, user_name: name, avatar_url: avatar });
    ui.openProfile(id);
  }

  function openForum(fid: number, fname: string) {
    if (fid > 0) workspace.openForum(fid, fname);
    else if (fname) {
      data.searchQuery = fname;
      workspace.openPage('search');
    }
  }

  function openMessage(item: TiebaMessageItem) {
    if (!item.thread_id) return;
    swrCache.seedThreadPreview({
      tid: item.thread_id,
      fid: item.forum_id || undefined,
      fname: item.forum_name || undefined,
      title: item.title || undefined,
      author_name: item.author_name || undefined,
      author_portrait: item.author_portrait || undefined,
      excerpt: item.content || undefined,
      create_time: item.created_at || undefined,
    });
    workspace.openThread({
      tid: item.thread_id,
      fid: item.forum_id || undefined,
      pid: item.post_id || undefined,
      cid: item.cid || undefined,
      title: item.title || undefined,
    });
  }

  function openAgreeThread(item: TiebaAgreeItem) {
    if (!item.tid) return;
    swrCache.seedThreadPreview({
      tid: item.tid,
      fid: item.fid || undefined,
      fname: item.fname || undefined,
      title: item.title || undefined,
    });
    workspace.openThread({
      tid: item.tid,
      fid: item.fid || undefined,
      pid: item.pid || undefined,
      title: item.title || undefined,
    });
  }

  function noticeAction(n: Notice): NoticeAction | null {
    const link = n.link_url && /^https?:\/\//i.test(n.link_url) ? n.link_url : null;
    const text = `${n.title} ${n.content}`;
    const todo = '去查看';
    const managedForums = data.forums.value.filter((f) => f.bawu_role !== 'none');
    const resolved = resolveNoticeForum(n, data.forums.value, managedForums, link);
    const managed = resolved?.managed;

    if (isKeywordIdentifyNotice(n, link)) {
      if (resolved && managed) {
        return { label: '去审核', run: () => workspace.openForum(resolved.fid, resolved.fname, 'keywords'), fallbackUrl: link ?? undefined };
      }
      if (data.hasManagedForums) {
        return { label: '去待审箱', run: () => workspace.openPage('inbox'), fallbackUrl: link ?? undefined };
      }
    }
    if (n.fid > 0 && text.includes('申诉') && (managed || n.id.startsWith('local:') || n.category === 'bazhu' || !data.forums.loaded)) {
      const fname = n.forum_name || managed?.fname || '';
      return { label: '去处理', run: () => workspace.openForum(n.fid, fname, 'appeals') };
    }
    if (n.tid > 0) return { label: todo, run: () => workspace.openThread({ tid: n.tid, fid: n.fid || undefined }) };
    if (n.category === 'bazhu' && data.hasManagedForums && text.includes('待审')) {
      return { label: '去处理', run: () => workspace.openPage('inbox') };
    }
    if (link) return { label: todo, run: () => openWebUrl(link, account?.id, '官方通知') };
    if (n.forum_name) return { label: `进入${forumTitle(n.forum_name)}`, run: () => openForum(n.fid, n.forum_name) };
    return null;
  }

  function preview(key: Category): { text: string; time: string; loading?: boolean } {
    const unread = unreadFor(key);
    if (key === 'private') return { text: privateUnread > 0 ? `有 ${privateUnread} 条新私信` : '查看私信对话', time: '' };
    if (isFeed(key)) {
      const feed = feedByKey[key];
      if (key === 'agree' && agrees.items[0]) {
        return { text: `${agrees.items[0].agreeer_name || '贴吧用户'}`, time: timeAgoText(agrees.items[0].created_at) };
      }
      if ((key === 'replies' || key === 'mentions') && feed.items[0]) {
        const x = feed.items[0] as TiebaMessageItem;
        return { text: `${x.author_name || '贴吧用户'}：${x.content || x.title}`, time: timeAgoText(x.created_at) };
      }
      if (key === 'fans' && fans.items[0]) {
        return { text: `${fans.items[0].nick_name || fans.items[0].user_name || '贴吧用户'} 关注了你`, time: '' };
      }
      if (feed.busy) return { text: '', time: '', loading: true };
      if (feed.error) return { text: '更新失败，点击重试', time: '' };
      if (unread > 0) return { text: `有 ${unread} 条新消息`, time: '' };
      const empty = { agree: '暂无点赞', replies: '暂无回复', mentions: '暂无 @ 我', fans: '暂无新粉丝' };
      return { text: empty[key], time: '' };
    }
    const latest = noticesByCategory[key][0];
    if (latest) return { text: latest.title || latest.content, time: timeAgoText(latest.created_at) };
    if (noticesBusy) return { text: '', time: '', loading: true };
    if (noticesError) return { text: '更新失败，点击重试', time: '' };
    return { text: `暂无${CATEGORY[key].label}`, time: '' };
  }
</script>

{#snippet skeleton()}
  <div class="divide-y divide-line" aria-busy="true" data-testid="messages-skeleton">
    {#each [0, 1, 2, 3, 4] as row (row)}
      <div class="flex gap-3 px-4 py-3.5">
        <span class="size-10 shrink-0 animate-pulse rounded-full bg-ink/10 dark:bg-white/[0.08]"></span>
        <div class="min-w-0 flex-1 space-y-2 py-0.5">
          <span class="block h-3.5 w-1/3 animate-pulse rounded bg-ink/10 dark:bg-white/[0.08]"></span>
          <span class="block h-3.5 w-4/5 animate-pulse rounded bg-ink/10 dark:bg-white/[0.08]"></span>
        </div>
      </div>
    {/each}
  </div>
{/snippet}

{#snippet errorState(message: string, retry: () => void)}
  <div class="flex flex-col items-center justify-center px-6 py-20 text-center">
    <p class="text-sm text-ink-2">{message}</p>
    <button type="button" class="btn mt-4" onclick={retry}>重试</button>
  </div>
{/snippet}

{#snippet emptyState(text: string)}
  <div class="flex flex-col items-center justify-center px-6 py-20 text-center text-ink-3">
    <Bell size={28} strokeWidth={1.5} class="mb-2 opacity-60" />
    <p class="text-sm">{text}</p>
  </div>
{/snippet}

{#snippet detail()}
  {#if isFeed(current!)}
    {const feed = $derived(currentFeed!)}
    {#if feed.busy}
      {@render skeleton()}
    {:else if feed.error && feed.items.length === 0}
      {@render errorState(feed.error, () => account && void feed.load(account.id, 1, true))}
    {:else if feed.items.length === 0}
      {@render emptyState(
        current === 'agree'
          ? '还没有收到点赞'
          : current === 'replies'
            ? '还没有收到回复'
            : current === 'mentions'
              ? '还没有人 @ 你'
              : '还没有新增粉丝',
      )}
    {:else if current === 'agree'}
      <MessagesSocialList
        mode="agree"
        agrees={agrees.items}
        hasMore={agrees.hasMore}
        loadingMore={agrees.loadingMore}
        onOpenProfile={openProfile}
        onOpenAgreeThread={openAgreeThread}
        onOpenForum={openForum}
        onLoadMore={() => account && void agrees.load(account.id, agrees.page + 1, false)}
      />
    {:else if current === 'fans'}
      <MessagesSocialList
        mode="fans"
        fans={fans.items}
        hasMore={fans.hasMore}
        loadingMore={fans.loadingMore}
        onOpenProfile={openProfile}
        onOpenAgreeThread={openAgreeThread}
        onOpenForum={openForum}
        onLoadMore={() => account && void fans.load(account.id, fans.page + 1, false)}
      />
    {:else}
      <MessagesMentionReplyList
        kind={current}
        items={current === 'replies' ? replies.items : mentions.items}
        hasMore={feed.hasMore}
        loadingMore={feed.loadingMore}
        onOpenProfile={openProfile}
        onOpenMessage={openMessage}
        onOpenForum={openForum}
        onLoadMore={() => account && void feed.load(account.id, feed.page + 1, false)}
      />
    {/if}
  {:else if current && current !== 'private'}
    {const list = $derived(noticesByCategory[current])}
    {const showExtra = $derived(current === 'bazhu' && extraReminders.length > 0)}
    {#if noticesBusy && !showExtra}
      {@render skeleton()}
    {:else if noticesError && list.length === 0 && !showExtra}
      {@render errorState(noticesError, () => account && void loadNotices(account.id, true))}
    {:else if list.length === 0 && !showExtra}
      {@render emptyState(`暂无${CATEGORY[current].label}`)}
    {:else}
      <MessagesNoticeList
        {list}
        showExtraReminders={showExtra}
        {extraReminders}
        {noticeAction}
        onOpenReminder={(item) => workspace.openForum(item.fid, item.forum_name, 'appeals')}
      />
    {/if}
  {/if}
{/snippet}

<div class="flex h-full flex-col bg-panel">
  <div class="flex min-h-0 flex-1">
    {#if !account}
      <div class="flex flex-1 flex-col items-center justify-center px-6 text-center">
        <MessageSquareMore size={32} strokeWidth={1.5} class="mb-3 text-ink-3 opacity-60" />
        <p class="text-sm text-ink-2">登录后查看点赞、回复、@ 我和系统通知</p>
        <button type="button" class="btn btn-primary mt-4" onclick={() => ui.openLogin()}>登录账号</button>
      </div>
    {:else}
      <!-- 统一容器：跨 portrait↔landscape（768px 断点）旋转时不卸载 PrivateMessagesPane，避免丢失当前私信会话 -->
      <aside
        class="min-h-0 flex-col bg-panel {ui.mobile
          ? selected === null
            ? 'flex min-w-0 flex-1'
            : 'hidden'
          : 'flex w-[220px] shrink-0 border-r border-line lg:w-[280px]'}"
      >
        <div class="{ui.mobile ? 'hidden' : 'flex'} shrink-0 items-center {ui.shortViewport ? 'h-10 justify-between px-3' : 'h-12 justify-between px-4'} border-b border-line">
          <div class="flex items-center gap-2">
            <h1 class="text-[15px] font-semibold text-ink">消息</h1>
            {#if totalUnread > 0}
              <span class="rounded-full bg-danger/10 px-1.5 py-0.5 text-[11px] font-medium text-danger tabular-nums">
                {totalUnread > 99 ? '99+' : totalUnread}
              </span>
            {/if}
          </div>
          <button type="button" class="btn btn-quiet btn-icon size-9" aria-label="刷新消息" disabled={refreshing} onclick={() => void refreshAll(true)}>
            <RefreshCw size={16} class={refreshing ? 'animate-spin' : ''} />
          </button>
        </div>
        <PullToRefresh class="scroll-y min-h-0 flex-1 {ui.mobile ? 'pb-20' : ''}" onRefresh={() => refreshAll(true)}>
          <MessagesSidebar selected={ui.mobile ? selected : viewing} {overviewKeys} {unreadFor} previewOf={preview} onOpen={openCategory} />
        </PullToRefresh>
      </aside>

      <div class="min-w-0 flex-1 flex-col {ui.mobile && selected === null ? 'hidden' : 'flex'}">
        {#if viewing === 'private' && (!ui.mobile || selected === 'private')}
          <!-- 移动端私信由 PrivateMessagesPane 自行渲染单层顶栏，避免双重 header -->
          <div class="min-h-0 flex-1">
            <PrivateMessagesPane
              accountId={account.id}
              onBackToCategories={ui.mobile ? () => (selected = null) : undefined}
            />
          </div>
        {:else if current}
          <div class="flex shrink-0 items-center justify-between gap-2 border-b border-line {ui.mobile ? 'h-12 px-2' : ui.shortViewport ? 'h-10 px-3' : 'h-12 px-4'}">
            <div class="flex min-w-0 items-center gap-1">
              {#if ui.mobile}
                <button type="button" class="btn btn-quiet btn-icon size-9" aria-label="返回消息列表" onclick={() => (selected = null)}>
                  <ArrowLeft size={18} />
                </button>
              {/if}
              <h2 class="truncate text-[15px] font-semibold text-ink">{CATEGORY[current].label}</h2>
            </div>
            {#if ui.mobile}
              <button type="button" class="btn btn-quiet btn-icon size-9" aria-label="刷新" disabled={refreshing} onclick={() => void refreshAll(true)}>
                <RefreshCw size={16} class={refreshing ? 'animate-spin' : ''} />
              </button>
            {/if}
          </div>
          {#key current}
            <PullToRefresh class="scroll-y min-h-0 flex-1 {ui.mobile ? 'pb-20' : ''}" onRefresh={() => refreshAll(true)}>
              {@render detail()}
            </PullToRefresh>
          {/key}
        {/if}
      </div>
    {/if}
  </div>
</div>
