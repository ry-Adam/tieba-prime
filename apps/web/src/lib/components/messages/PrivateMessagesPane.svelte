<script lang="ts">
  import { untrack } from 'svelte';
  import { isImeComposing } from '$lib/utils/keyboard';
  import { uniqueKey } from '$lib/utils/dedupe';
  import AlertCircle from 'lucide-svelte/icons/alert-circle';
  import ArrowLeft from 'lucide-svelte/icons/arrow-left';
  import ExternalLink from 'lucide-svelte/icons/external-link';
  import Info from 'lucide-svelte/icons/info';
  import LoaderCircle from 'lucide-svelte/icons/loader-circle';
  import MessageSquare from 'lucide-svelte/icons/message-square';
  import RotateCw from 'lucide-svelte/icons/rotate-cw';
  import Send from 'lucide-svelte/icons/send';
  import User from 'lucide-svelte/icons/user';
  import { openWebUrl } from '$lib/actions';
  import { api, errorText } from '$lib/api';
  import { formatActionError } from '$lib/utils/error';
  import Avatar from '$lib/components/ui/Avatar.svelte';
  import PullToRefresh from '$lib/components/ui/PullToRefresh.svelte';
  import { webSpaceOf } from '$lib/desktop-bridge';
  import { data } from '$lib/stores/data.svelte';
  import { swrCache } from '$lib/stores/swr-cache';
  import { workspace } from '$lib/stores/workspace.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import type { PrivateMessageContact, PrivateMessageItem } from '$lib/types';
  import { formatClock } from '$lib/utils/format';
  import RichText from '$lib/components/browse/RichText.svelte';
  import PrivateMessageMediaBubble from './PrivateMessageMediaBubble.svelte';
  import {
    privateMessageCacheKey,
    privateMessageImageUrls,
    resolvePrivateMessageKind,
    shouldApplyPrivateMessageResult,
  } from '$lib/utils/private-messages';
  import { noticeImageProxyUrl, webUrl } from '$lib/utils/links';

  let {
    accountId,
    onUnreadChange,
    onBackToCategories,
  }: {
    accountId: string;
    onUnreadChange?: (total: number) => void;
    onBackToCategories?: () => void;
  } = $props();

  const initialPmContacts = (() => {
    const id = accountId;
    return id && swrCache.scope === id ? swrCache.getPmContacts(id) : null;
  })();

  let contacts = $state<PrivateMessageContact[]>(initialPmContacts?.items ?? []);
  let contactsLoading = $state(false);
  let contactsError = $state<string | null>(null);
  let hasMoreContacts = $state(initialPmContacts?.hasMore ?? false);
  let nextOffset = $state(initialPmContacts?.nextOffset ?? 0);
  let totalUnread = $state(initialPmContacts?.totalUnread ?? 0);

  let selected = $state<PrivateMessageContact | null>(null);
  $effect(() => {
    if (!ui.mobile || !selected || ui.drawerOpen || workspace.activeId !== 'page:messages') return;
    return untrack(() =>
      ui.pushLayer('private-chat', () => {
        saveDraft(activePeerUid, draftText);
        msgSeq += 1;
        activePeerUid = null;
        selected = null;
      }),
    );
  });

  type UiPrivateMessage = PrivateMessageItem & {
    clientKey?: string;
    sendState?: 'sending' | 'sent' | 'failed';
    sendError?: string | null;
    fallbackUrl?: string | null;
    degraded?: boolean;
  };

  type CachedPeerHistory = {
    messages: UiPrivateMessage[];
    hasMore: boolean;
    nextCursor: number;
    limitedNotice: string | null;
  };

  let messages = $state<UiPrivateMessage[]>([]);
  let msgLoading = $state(false);
  let msgError = $state<string | null>(null);
  let hasMoreMsg = $state(false);
  let nextCursor = $state(0);
  let limitedNotice = $state<string | null>(null);
  let msgScrollEl = $state<HTMLElement>();

  let draftText = $state('');
  let sendDegradedNotice = $state<string | null>(null);
  let sendFallbackUrl = $state<string | null>(null);
  let optimisticSeq = 0;

  let contactSeq = 0;
  let msgSeq = 0;
  let activePeerUid: number | null = null;
  // eslint-disable-next-line svelte/prefer-svelte-reactivity -- imperative history cache, never read in template/$derived
  const messageCache = new Map<string, CachedPeerHistory>();
  // eslint-disable-next-line svelte/prefer-svelte-reactivity -- imperative draft map, never read in template/$derived
  const draftsByPeer = new Map<string, string>();

  function peerDraftKey(uid: number): string {
    return privateMessageCacheKey(accountId, uid);
  }

  function saveDraft(uid: number | null, text: string) {
    if (uid === null) return;
    const key = peerDraftKey(uid);
    if (text) draftsByPeer.set(key, text);
    else draftsByPeer.delete(key);
  }

  const account = $derived(data.accounts.value.find((a) => a.id === accountId) ?? data.defaultAccount);
  const lightboxImages = $derived.by(() => {
    const urls: string[] = [];
    for (const m of messages) {
      if (resolvePrivateMessageKind(m) !== 'image') continue;
      const pair = privateMessageImageUrls(m);
      const proxied = noticeImageProxyUrl(pair.fullUrl || pair.thumbUrl);
      if (proxied && !urls.includes(proxied)) urls.push(proxied);
    }
    return urls;
  });

  function notifyUnread(next: number) {
    totalUnread = Math.max(0, next);
    onUnreadChange?.(totalUnread);
  }

  async function loadContacts(offset = 0, forceRefresh = false) {
    const targetAccountId = accountId;
    const mine = ++contactSeq;
    contactsError = null;
    if (offset === 0 && !forceRefresh) {
      const cached = swrCache.scope === targetAccountId ? swrCache.getPmContacts(targetAccountId) : null;
      if (cached) {
        contacts = cached.items;
        hasMoreContacts = cached.hasMore;
        nextOffset = cached.nextOffset;
        notifyUnread(cached.totalUnread);
        contactsLoading = false;
      } else {
        contactsLoading = true;
      }
    } else if (offset > 0 || contacts.length === 0) {
      contactsLoading = true;
    }

    try {
      const res = await api.privateContacts({ account_id: targetAccountId, offset });
      if (mine !== contactSeq) return;
      contacts = offset === 0 ? res.contacts : [...contacts, ...res.contacts];
      hasMoreContacts = res.has_more;
      nextOffset = res.next_offset;
      notifyUnread(res.total_unread);
      if (offset === 0) {
        swrCache.setPmContacts(
          targetAccountId,
          {
            items: res.contacts,
            hasMore: res.has_more,
            nextOffset: res.next_offset,
            totalUnread: res.total_unread,
          },
          targetAccountId,
        );
      }
    } catch (e) {
      if (mine !== contactSeq) return;
      contactsError = errorText(e);
    } finally {
      if (mine === contactSeq) {
        contactsLoading = false;
      }
    }
  }

  function scrollMessagesToBottom() {
    requestAnimationFrame(() => {
      if (msgScrollEl) msgScrollEl.scrollTop = msgScrollEl.scrollHeight;
    });
  }

  // 软键盘弹出或手机横屏视口收缩时保持最新私信气泡贴底可见，不被底部输入框遮挡
  $effect(() => {
    const _uid = selected?.uid;
    const _vh = ui.viewportHeight;
    const _ime = ui.imeInset;
    void _vh;
    void _ime;
    if (_uid != null && messages.length > 0) {
      untrack(() => scrollMessagesToBottom());
    }
  });

  async function loadMessages(
    contact: PrivateMessageContact,
    opts?: { cursor?: number; prepend?: boolean },
  ) {
    const targetUid = contact.uid;
    const targetAccountId = accountId;
    const cacheKey = privateMessageCacheKey(targetAccountId, targetUid);
    const mine = ++msgSeq;
    activePeerUid = targetUid;
    msgLoading = true;
    msgError = null;
    if (!opts?.prepend) {
      limitedNotice = null;
      sendDegradedNotice = null;
      sendFallbackUrl = null;
    }
    try {
      const res = await api.privateMessages(targetUid, {
        account_id: targetAccountId,
        cursor: opts?.cursor,
        last_msg_id: opts?.cursor ? undefined : contact.last_msg_id,
      });
      if (
        !shouldApplyPrivateMessageResult(
          { activePeerUid, latestSeq: msgSeq },
          { targetUid, seq: mine },
        )
      ) {
        return;
      }
      if (opts?.prepend) {
        messages = [...res.messages, ...messages];
      } else {
        const pendingLocal =
          selected?.uid === targetUid
            ? messages.filter((m) => m.sendState === 'sending' || m.sendState === 'failed')
            : [];
        const serverIds = new Set(res.messages.map((m) => m.msg_id));
        const keptLocal = pendingLocal.filter((m) => !serverIds.has(m.msg_id));
        messages = [...res.messages, ...keptLocal];
      }
      hasMoreMsg = res.has_more;
      nextCursor = res.next_cursor;
      limitedNotice = res.limited_notice ?? null;
      messageCache.set(cacheKey, {
        messages: messages.filter((m) => !m.sendState || m.sendState === 'sent'),
        hasMore: hasMoreMsg,
        nextCursor,
        limitedNotice,
      });
      if (!opts?.prepend) {
        scrollMessagesToBottom();
      }
    } catch (e) {
      if (
        !shouldApplyPrivateMessageResult(
          { activePeerUid, latestSeq: msgSeq },
          { targetUid, seq: mine },
        )
      ) {
        return;
      }
      msgError = errorText(e);
    } finally {
      if (
        shouldApplyPrivateMessageResult(
          { activePeerUid, latestSeq: msgSeq },
          { targetUid, seq: mine },
        )
      ) {
        msgLoading = false;
      }
    }
  }

  function selectContact(contact: PrivateMessageContact) {
    const prevUid = activePeerUid;
    const switching = prevUid !== contact.uid;
    if (switching) {
      saveDraft(prevUid, draftText);
      draftText = draftsByPeer.get(peerDraftKey(contact.uid)) ?? '';
    }
    selected = contact;
    activePeerUid = contact.uid;
    sendDegradedNotice = null;
    sendFallbackUrl = null;
    msgError = null;
    if (switching) {
      // 立即作废上一个联系人的在途请求，并同步切换为新联系人的独立缓存（无缓存则清空显示骨架屏），
      // 杜绝切换联系人时残留上一个人历史消息或竞态串话。
      msgSeq += 1;
      const cached = messageCache.get(privateMessageCacheKey(accountId, contact.uid));
      if (cached) {
        messages = cached.messages;
        hasMoreMsg = cached.hasMore;
        nextCursor = cached.nextCursor;
        limitedNotice = cached.limitedNotice;
        scrollMessagesToBottom();
      } else {
        messages = [];
        hasMoreMsg = false;
        nextCursor = 0;
        limitedNotice = null;
      }
    }
    void loadMessages(contact);
  }

  function formatMsgTime(ts: number): string {
    if (!ts) return '';
    const d = new Date(ts < 1e12 ? ts * 1000 : ts);
    const now = new Date();
    const sameDay =
      d.getFullYear() === now.getFullYear() &&
      d.getMonth() === now.getMonth() &&
      d.getDate() === now.getDate();
    return sameDay ? formatClock(d) : `${d.getMonth() + 1}-${String(d.getDate()).padStart(2, '0')} ${formatClock(d)}`;
  }

  function updateLocalMessage(
    targetUid: number,
    clientKey: string,
    patch: Partial<UiPrivateMessage>,
  ) {
    if (selected?.uid !== targetUid) return;
    messages = messages.map((item) =>
      item.clientKey === clientKey ? { ...item, ...patch } : item,
    );
  }

  async function dispatchPrivateMessage(targetUid: number, clientKey: string, text: string) {
    try {
      const res = await api.sendPrivateMessage({
        chat_uid: targetUid,
        content: text,
        account_id: accountId,
      });
      if (res.degraded || !res.sent) {
        const reason = res.reason || '当前私信发送受限，请在独立账号空间打开贴吧私信完成发送。';
        const fallback = res.fallback_url || webUrl.privateMsg;
        if (selected?.uid === targetUid) {
          messages = messages.filter((item) => item.clientKey !== clientKey);
          if (!draftText.trim()) draftText = text;
          sendDegradedNotice = reason;
          sendFallbackUrl = fallback;
        }
        ui.toast(reason, 'danger');
        return;
      }
      const confirmedAt = res.created_at ?? Math.floor(Date.now() / 1000);
      updateLocalMessage(targetUid, clientKey, {
        ...(res.msg_id != null ? { msg_id: res.msg_id } : {}),
        created_at: confirmedAt,
        sendState: 'sent',
        degraded: false,
        sendError: null,
      });
      contacts = contacts.map((c) =>
        c.uid === targetUid ? { ...c, last_msg: text, last_time: confirmedAt } : c,
      );
      if (selected?.uid === targetUid) {
        sendDegradedNotice = null;
        sendFallbackUrl = null;
      }
    } catch (err) {
      const msg = formatActionError('发送失败', err);
      if (selected?.uid === targetUid) {
        messages = messages.filter((item) => item.clientKey !== clientKey);
        if (!draftText.trim()) draftText = text;
      }
      if (msg) ui.toast(msg, 'danger');
    }
  }

  function sendMessage(e: Event) {
    e.preventDefault();
    if (!selected) return;
    const text = draftText.trim();
    if (!text) return;
    const targetUid = selected.uid;
    const clientKey = `pm-${++optimisticSeq}-${Date.now()}`;
    const nowSec = Math.floor(Date.now() / 1000);
    draftText = '';
    draftsByPeer.delete(peerDraftKey(targetUid));
    sendDegradedNotice = null;
    sendFallbackUrl = null;
    messages = [
      ...messages,
      {
        clientKey,
        msg_id: -(Date.now() * 1000 + optimisticSeq),
        from_uid: 0,
        is_self: true,
        msg_type: 1,
        kind: 'text',
        content: text,
        image_url: null,
        media: null,
        created_at: nowSec,
        sendState: 'sending',
        sendError: null,
      },
    ];
    scrollMessagesToBottom();
    void dispatchPrivateMessage(targetUid, clientKey, text);
  }

  function retryMessage(item: UiPrivateMessage) {
    if (!selected || !item.clientKey || item.sendState === 'sending') return;
    const targetUid = selected.uid;
    sendDegradedNotice = null;
    sendFallbackUrl = null;
    updateLocalMessage(targetUid, item.clientKey, {
      sendState: 'sending',
      sendError: null,
      degraded: false,
    });
    void dispatchPrivateMessage(targetUid, item.clientKey, item.content);
  }

  let loadedAccountId = (() => {
    return accountId;
  })();

  $effect(() => {
    const id = accountId;
    untrack(() => {
      if (id !== loadedAccountId) {
        loadedAccountId = id;
        msgSeq += 1;
        activePeerUid = null;
        selected = null;
        messages = [];
        hasMoreMsg = false;
        nextCursor = 0;
        msgError = null;
        limitedNotice = null;
        messageCache.clear();
        const cached = id && swrCache.scope === id ? swrCache.getPmContacts(id) : null;
        contacts = cached?.items ?? [];
        hasMoreContacts = cached?.hasMore ?? false;
        nextOffset = cached?.nextOffset ?? 0;
        notifyUnread(cached?.totalUnread ?? 0);
      }
      void loadContacts(0, false);
    });
  });
</script>

<div class="flex h-full min-h-0 bg-panel">
  <div class="flex w-72 shrink-0 flex-col border-r border-line max-md:w-full {selected ? 'max-md:hidden' : ''}">
    <div class="flex items-center justify-between border-b border-line px-3.5 {ui.shortViewport ? 'py-1.5' : 'py-2.5'} text-xs">
      <div class="flex min-w-0 items-center gap-1.5">
        {#if onBackToCategories}
          <button
            type="button"
            class="btn btn-quiet btn-icon -ml-1.5 size-9 shrink-0"
            aria-label="返回消息列表"
            onclick={onBackToCategories}
          >
            <ArrowLeft size={18} />
          </button>
        {/if}
        <span class="font-medium text-ink">
        联系人 {#if totalUnread > 0}<span class="text-danger-text tabular-nums">({totalUnread} 未读)</span>{/if}
      </span>
      </div>
    </div>

    <PullToRefresh class="scroll-y min-h-0 flex-1" onRefresh={() => loadContacts(0, true)}>
      {#if contactsLoading && contacts.length === 0}
        <div class="divide-y divide-line" aria-busy="true" aria-label="正在加载联系人" data-testid="pm-contacts-skeleton">
          {#each { length: 6 } as _, i (i)}
            <div class="flex items-center gap-2.5 px-3 py-2.5">
              <span class="block size-9 shrink-0 animate-pulse rounded-full bg-ink/10 dark:bg-white/[0.08]"></span>
              <div class="min-w-0 flex-1 space-y-1.5">
                <div class="flex items-center justify-between gap-2">
                  <span class="block h-3.5 w-24 animate-pulse rounded-sm bg-ink/10 dark:bg-white/[0.08]"></span>
                  <span class="block h-3 w-10 shrink-0 animate-pulse rounded-sm bg-ink/10 dark:bg-white/[0.08]"></span>
                </div>
                <span class="block h-3 animate-pulse rounded-sm bg-ink/10 dark:bg-white/[0.08] {i % 2 === 0 ? 'w-3/4' : 'w-2/3'}"></span>
              </div>
            </div>
          {/each}
        </div>
      {:else if contactsError && contacts.length === 0}
        <div class="px-6 py-10 text-center text-xs text-danger-text">
          <p class="leading-relaxed">{contactsError}</p>
          <button type="button" class="link mt-2" onclick={() => void loadContacts(0, true)}>重试</button>
        </div>
      {:else if contacts.length === 0}
        <div class="flex h-full flex-col items-center justify-center px-6 py-14 text-center">
          <MessageSquare size={26} class="mb-2.5 text-ink-3" />
          <p class="mx-auto max-w-xs text-xs leading-relaxed text-ink-3">暂无私信</p>
        </div>
      {:else}
        <ul class="divide-y divide-line">
          {#each contacts as c, __i (uniqueKey(c.uid, __i))}
            <li>
              <button
                type="button"
                data-testid="pm-contact-item"
                class="flex w-full items-center gap-2.5 px-3 py-2.5 text-left transition-colors hover:bg-hover {selected?.uid === c.uid ? 'bg-accent-soft/50' : ''}"
                onclick={() => selectContact(c)}
              >
                <Avatar src={c.avatar_url} name={c.nick_name || c.user_name || '贴吧用户'} size={36} />
                <div class="min-w-0 flex-1">
                  <div class="flex items-center justify-between gap-2">
                    <span class="truncate text-xs font-medium text-ink">{c.nick_name || c.user_name || '贴吧用户'}</span>
                    {#if c.unread > 0}
                      <span class="shrink-0 rounded-full bg-danger px-1.5 text-[10px] font-medium text-white tabular-nums">
                        {c.unread}
                      </span>
                    {/if}
                  </div>
                </div>
              </button>
            </li>
          {/each}
        </ul>
        {#if hasMoreContacts}
          <div class="p-3 text-center">
            <button type="button" class="btn h-8 px-3 text-xs" disabled={contactsLoading} onclick={() => void loadContacts(nextOffset, false)}>
              加载更多
            </button>
          </div>
        {/if}
      {/if}
    </PullToRefresh>
  </div>

  <div class="flex min-w-0 flex-1 flex-col {!selected ? 'max-md:hidden' : ''}">
    {#if !selected}
      <div class="flex h-full flex-col items-center justify-center px-6 py-16 text-center">
        <MessageSquare size={28} class="mb-3 text-ink-3" />
        <p class="mx-auto max-w-xs text-sm leading-relaxed text-ink-2">请选择联系人</p>
      </div>
    {:else}
      <div class="flex shrink-0 items-center justify-between gap-2 border-b border-line px-4 {ui.shortViewport ? 'py-1.5' : 'py-2.5'}">
        <div class="flex min-w-0 items-center gap-2">
          <button
            type="button"
            class="btn btn-quiet btn-icon size-9 md:hidden"
            aria-label="返回联系人列表"
            onclick={() => {
              saveDraft(activePeerUid, draftText);
              msgSeq += 1;
              activePeerUid = null;
              selected = null;
            }}
          >
            <ArrowLeft size={16} />
          </button>
          <Avatar src={selected.avatar_url} name={selected.nick_name || selected.user_name} size={28} />
          <span class="truncate text-sm font-medium text-ink">{selected.nick_name || selected.user_name}</span>
        </div>
        <div class="flex shrink-0 items-center gap-1">
          {#if selected.portrait}
            <button
              type="button"
              class="btn btn-quiet h-9 gap-1 px-2 text-xs"
              onclick={() => {
                if (!selected) return;
                data.seedUser({ portrait: selected.portrait, nick_name: selected.nick_name, user_name: selected.user_name, avatar_url: selected.avatar_url });
                ui.openProfile(selected.portrait);
              }}
            >
              <User size={13} />资料
            </button>
          {/if}
        </div>
      </div>

      <PullToRefresh
        bind:scroller={msgScrollEl}
        class="scroll-y min-h-0 flex-1 space-y-3 p-4"
        onRefresh={() => (selected ? loadMessages(selected) : undefined)}
      >
        {#if limitedNotice}
          <div class="flex items-start gap-2 rounded-lg border border-line bg-sunken/60 px-3 py-2 text-xs text-ink-2">
            <Info size={14} class="mt-0.5 shrink-0 text-ink-3" />
            <span>{limitedNotice}</span>
          </div>
        {/if}
        {#if hasMoreMsg}
          <div class="text-center">
            <button
              type="button"
              class="btn h-7 px-3 text-xs max-md:min-h-9 pointer-coarse:min-h-9"
              disabled={msgLoading}
              onclick={() => selected && void loadMessages(selected, { cursor: nextCursor, prepend: true })}
            >
              查看更早消息
            </button>
          </div>
        {/if}
        {#if msgLoading && messages.length === 0}
          <div class="space-y-3">
            <div class="h-12 w-52 skeleton rounded-2xl"></div>
            <div class="ml-auto h-12 w-48 skeleton rounded-2xl"></div>
          </div>
        {:else if msgError && messages.length === 0}
          <div class="px-6 py-10 text-center text-xs text-danger-text">{msgError}</div>
        {:else if messages.length === 0}
          <p class="mx-auto max-w-xs px-6 py-10 text-center text-xs leading-relaxed text-ink-3">暂无历史私信记录</p>
        {:else}
          {#each messages as m, __i (uniqueKey(m.clientKey ?? m.msg_id, __i))}
            {const prevMsg = $derived(__i > 0 ? messages[__i - 1] : null)}
            {const curDay = $derived(m.created_at ? new Date(Number(m.created_at) * 1000).toLocaleDateString('zh-CN', { year: 'numeric', month: 'numeric', day: 'numeric' }) : '')}
            {const prevDay = $derived(prevMsg?.created_at ? new Date(Number(prevMsg.created_at) * 1000).toLocaleDateString('zh-CN', { year: 'numeric', month: 'numeric', day: 'numeric' }) : '')}
            {#if curDay && curDay !== prevDay}
              <div class="flex justify-center py-1" data-testid="pm-date-divider">
                <span class="rounded-full bg-sunken/80 px-2.5 py-0.5 text-[10px] text-ink-3 tabular-nums">{curDay}</span>
              </div>
            {/if}
            {#if resolvePrivateMessageKind(m) === 'recall' || resolvePrivateMessageKind(m) === 'system'}
              <div class="flex justify-center py-0.5" data-testid="pm-system-pill">
                <span class="rounded-full bg-sunken px-3 py-1 text-[11px] text-ink-3">
                  {m.content}
                </span>
              </div>
            {:else if resolvePrivateMessageKind(m) === 'image' || resolvePrivateMessageKind(m) === 'sticker' || resolvePrivateMessageKind(m) === 'thread_share' || resolvePrivateMessageKind(m) === 'video'}
              <div class="flex flex-col {m.is_self ? 'items-end' : 'items-start'}">
                <div class="max-w-[84%]">
                  <PrivateMessageMediaBubble message={m} allImageUrls={lightboxImages} />
                </div>
                {#if m.created_at}
                  <span class="mt-0.5 px-1 text-[10px] text-ink-3 tabular-nums">{formatMsgTime(m.created_at)}</span>
                {/if}
              </div>
            {:else}
            <div class="flex flex-col {m.is_self ? 'items-end' : 'items-start'}">
              <div class="flex max-w-[84%] items-end gap-1.5 {m.is_self ? 'flex-row' : 'flex-row-reverse'}">
                {#if m.is_self && m.sendState === 'sending'}
                  <span
                    class="mb-1 inline-flex shrink-0 items-center text-ink-3"
                    aria-label="发送中"
                  >
                    <LoaderCircle size={12} class="animate-spin text-accent-text" />
                  </span>
                {:else if m.is_self && m.sendState === 'failed'}
                  <button
                    type="button"
                    class="mb-1 inline-flex shrink-0 items-center gap-1 rounded-full border border-danger/40 bg-danger-soft/85 px-2 py-0.5 text-[11px] font-medium text-danger-text transition hover:bg-danger-soft"
                    title={m.sendError || '发送失败，点击重发'}
                    onclick={() => retryMessage(m)}
                  >
                    <RotateCw size={11} />
                    <span>重发</span>
                  </button>
                {/if}
                <div
                  class="min-w-0 rounded-2xl px-3.5 py-2 text-[13px] leading-relaxed transition-opacity {m.is_self
                    ? 'rounded-br-sm bg-accent text-accent-ink'
                    : 'rounded-bl-sm border border-line bg-sunken text-ink dark:bg-white/[0.06]'} {m.sendState === 'sending'
                    ? 'opacity-80'
                    : m.sendState === 'failed'
                      ? 'ring-1 ring-danger/55'
                      : ''}"
                >
                  {#if resolvePrivateMessageKind(m) === 'voice' || resolvePrivateMessageKind(m) === 'unknown'}
                    <PrivateMessageMediaBubble message={m} />
                  {:else}
                    <p class="whitespace-pre-wrap break-words"><RichText text={m.content} linkify={!m.is_self} /></p>
                  {/if}
                  <div class="mt-1 flex items-center justify-end gap-1.5 text-[10px] opacity-75 tabular-nums">
                    {#if m.sendState === 'sending'}
                      <span>发送中…</span>
                    {:else if m.sendState === 'failed'}
                      <span class="inline-flex items-center gap-0.5">
                        <AlertCircle size={10} />
                        <span>发送失败</span>
                      </span>
                    {:else if m.created_at}
                      <span>{formatMsgTime(m.created_at)}</span>
                    {/if}
                  </div>
                </div>
              </div>
              {#if m.is_self && m.sendState === 'failed' && m.sendError}
                <div class="mt-1 flex max-w-[84%] flex-wrap items-center justify-end gap-2 text-[11px] text-danger-text">
                  <span class="truncate">{m.sendError}</span>
                  {#if m.degraded}
                    <button
                      type="button"
                      class="shrink-0 font-medium text-accent-text hover:underline"
                      onclick={() => openWebUrl(m.fallbackUrl || webUrl.privateMsg, webSpaceOf(account), '贴吧私信')}
                    >
                      打开贴吧私信
                    </button>
                  {/if}
                </div>
              {/if}
            </div>
            {/if}
          {/each}
        {/if}
      </PullToRefresh>

      <div class="shrink-0 border-t border-line bg-bg/40 p-3 space-y-2">
        {#if sendDegradedNotice}
          <div class="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-warn/35 bg-warn-soft/45 px-3 py-2 text-xs text-warn-text">
            <span class="min-w-0 flex-1 leading-relaxed">{sendDegradedNotice}</span>
            <button
              type="button"
              class="btn h-8 shrink-0 gap-1 px-2.5 text-[11px] pointer-coarse:min-h-9"
              onclick={() => openWebUrl(sendFallbackUrl || webUrl.privateMsg, webSpaceOf(account), '贴吧私信')}
            >
              <ExternalLink size={12} />在独立账号空间打开贴吧私信
            </button>
          </div>
        {/if}
        <form onsubmit={sendMessage} class="flex items-end gap-2">
          <textarea
            rows="1"
            bind:value={draftText}
            placeholder="输入私信内容…"
            class="field max-h-28 min-h-[38px] flex-1 resize-none py-2 text-sm max-md:text-base pointer-coarse:text-base"
            oninput={() => saveDraft(activePeerUid, draftText)}
            onkeydown={(e) => {
              if (e.key === 'Enter' && !e.shiftKey && !isImeComposing(e)) {
                e.preventDefault();
                sendMessage(e);
              }
            }}
          ></textarea>
          <button
            type="submit"
            class="btn btn-primary h-[38px] shrink-0 gap-1 px-3.5 text-xs"
            disabled={!draftText.trim()}
          >
            <Send size={13} />发送
          </button>
        </form>
      </div>
    {/if}
  </div>
</div>
