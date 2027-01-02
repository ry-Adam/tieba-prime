<script lang="ts">
  import ArrowLeft from 'lucide-svelte/icons/arrow-left';
  import Sparkles from 'lucide-svelte/icons/sparkles';
  import { ui } from '$lib/stores/ui.svelte';
  import MessageCircle from 'lucide-svelte/icons/message-circle';
  import Send from 'lucide-svelte/icons/send';
  import type { PrivateMessageItem } from '$lib/types';
  import { uniqueKey } from '$lib/utils/dedupe';
  import { timeAgo } from '$lib/utils/format';
  import { isImeComposing } from '$lib/utils/keyboard';
  import { webUrl } from '$lib/utils/links';
  import Avatar from '../ui/Avatar.svelte';
  import PrivateMessageMediaBubble from '../messages/PrivateMessageMediaBubble.svelte';
  import PullToRefresh from '../ui/PullToRefresh.svelte';
  import State from '../ui/State.svelte';
  import { iconButton } from './profile-helpers';

  let {
    shownName,
    avatarUrl,
    chatScroll = $bindable<HTMLElement | undefined>(undefined),
    chatInput = $bindable<HTMLTextAreaElement | undefined>(undefined),
    draft = $bindable(''),
    messages,
    pendingMsgIds,
    chatLoading,
    chatError,
    chatNotice,
    chatMore,
    sending,
    sendProblem,
    onClose,
    onLoadChat,
    onSendChat,
    onOpenWebUrl,
  }: {
    shownName: string;
    avatarUrl: string;
    chatScroll: HTMLElement | undefined;
    chatInput: HTMLTextAreaElement | undefined;
    draft: string;
    messages: PrivateMessageItem[];
    pendingMsgIds: Record<number, boolean>;
    chatLoading: boolean;
    chatError: string | null;
    chatNotice: string | null;
    chatMore: boolean;
    sending: boolean;
    sendProblem: { text: string; url: string } | null;
    onClose: () => void;
    onLoadChat: (older?: boolean) => void;
    onSendChat: () => void;
    onOpenWebUrl: (url: string) => void;
  } = $props();

  const allImageUrls = $derived(
    messages.map((m) => m.image_url).filter((u): u is string => Boolean(u && u.trim())),
  );
</script>

<section
  class="absolute inset-0 z-30 flex flex-col bg-panel"
  aria-label="与 {shownName} 的私信"
  data-testid="profile-chat"
>
  <header class="flex min-h-12 shrink-0 items-center gap-1 border-b border-line px-2 pt-[env(safe-area-inset-top,0px)] pr-[max(0.5rem,env(safe-area-inset-right,0px))] pl-[max(0.5rem,env(safe-area-inset-left,0px))]">
    <button type="button" class={iconButton} aria-label="返回主页" onclick={onClose}><ArrowLeft size={20} /></button>
    <Avatar src={avatarUrl} name={shownName} size={28} />
    <span class="ml-1 min-w-0 flex-1 truncate text-sm font-semibold text-ink">{shownName}</span>
    <button
      type="button"
      class="{iconButton} {ui.assistantOpen ? 'bg-accent-soft text-accent-text' : ''}"
      aria-label="打开 AI 助手"
      title="打开 AI 助手"
      data-testid="profile-dm-assistant-btn"
      onclick={() => (ui.assistantOpen = !ui.assistantOpen)}
    >
      <Sparkles size={19} />
    </button>
  </header>
  <PullToRefresh bind:scroller={chatScroll} class="scroll-y min-h-0 flex-1 space-y-3 bg-bg p-4" onRefresh={() => onLoadChat()}>
    {#if chatNotice}<p class="rounded-lg bg-sunken px-3 py-2 text-xs text-ink-2">{chatNotice}</p>{/if}
    {#if chatMore}
      <div class="text-center"><button type="button" class="btn" disabled={chatLoading} onclick={() => onLoadChat(true)}>查看更早消息</button></div>
    {/if}
    {#if chatError}
      <State compact title="对话加载失败" text={chatError} retry={() => onLoadChat()} />
    {:else if chatLoading && !messages.length}
      <State compact loading />
    {:else if !messages.length}
      <State compact icon={MessageCircle} text="暂无私信" />
    {/if}
    {#each messages as m, __i (uniqueKey(m.msg_id, __i))}
      {const isPending = $derived(Boolean(pendingMsgIds[m.msg_id]))}
      <div class="flex {m.is_self ? 'justify-end' : 'justify-start'}">
        <div
          class="max-w-[78%] rounded-2xl px-3.5 py-2 text-sm leading-relaxed {m.is_self
            ? 'rounded-br-sm bg-accent text-accent-ink'
            : 'rounded-bl-sm border border-line bg-panel text-ink'} {isPending ? 'opacity-85' : ''}"
        >
          {#if m.image_url}
            <PrivateMessageMediaBubble message={m} {allImageUrls} />
          {:else if m.content}
            <p class="whitespace-pre-wrap break-words">{m.content}</p>
          {/if}
          <span class="mt-1 block text-[11px] opacity-70">{isPending ? '发送中…' : timeAgo(m.created_at)}</span>
        </div>
      </div>
    {/each}
  </PullToRefresh>
  <footer class="shrink-0 border-t border-line bg-panel p-3 pb-[calc(12px+env(safe-area-inset-bottom))]">
    {#if sendProblem}
      {const problem = $derived(sendProblem)}
      <div class="mb-2 flex items-center gap-2 rounded-lg bg-warn-soft px-3 py-2 text-xs text-warn-text">
        <span class="min-w-0 flex-1">{problem.text}</span>
        <button
          type="button"
          class="btn"
          onclick={() => onOpenWebUrl(problem.url || webUrl.privateMsg)}>打开网页私信</button
        >
      </div>
    {/if}
    <form
      class="flex items-end gap-2"
      onsubmit={(e) => {
        e.preventDefault();
        onSendChat();
      }}
    >
      <textarea
        bind:this={chatInput}
        bind:value={draft}
        rows="1"
        class="field max-h-28 min-h-10 flex-1 resize-none! max-md:text-base pointer-coarse:text-base"
        placeholder="输入私信内容…"
        aria-label="私信内容"
        onkeydown={(e) => {
          if (e.key === 'Enter' && !e.shiftKey && !isImeComposing(e)) {
            e.preventDefault();
            onSendChat();
          }
        }}
      ></textarea>
      <button class="btn btn-primary h-10" disabled={sending || !draft.trim()}><Send size={14} />{sending ? '发送中' : '发送'}</button>
    </form>
  </footer>
</section>
