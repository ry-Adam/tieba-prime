<script lang="ts">
  import { ui } from '$lib/stores/ui.svelte';
  import ArrowUp from 'lucide-svelte/icons/arrow-up';
  import LoaderCircle from 'lucide-svelte/icons/loader-circle';
  import MessageSquare from 'lucide-svelte/icons/message-square';
  import MessageSquarePlus from 'lucide-svelte/icons/message-square-plus';
  import Sparkles from 'lucide-svelte/icons/sparkles';
  import Star from 'lucide-svelte/icons/star';
  import X from 'lucide-svelte/icons/x';
  import { openWebUrl, webUrl } from '$lib/actions';
  import { readingPrefs } from '$lib/stores/prefs.svelte';
  import { countText } from '$lib/utils/format';
  import type { FailedReplyState } from './thread-helpers';

  interface Props {
    showBar: boolean;
    hasThread: boolean;
    tid: number;
    title: string;
    resolvedAccountId: string | undefined;
    replyBusy: boolean;
    replyOpen: boolean;
    sendingReplyPreview: string | null;
    failedReply: FailedReplyState | null;
    replyNeedsCaptcha: boolean;
    lzOnly: boolean;
    opDisplayReplyNum: number;
    isSaved: boolean;
    bookmarkBusy: boolean;
    showBackTop: boolean;
    onReply: () => void;
    onRetryFailed: (failed: FailedReplyState) => void;
    onEditFailed: (failed: FailedReplyState) => void;
    onDismissFailed: () => void;
    onDismissCaptcha: () => void;
    onOpenDraft: () => void;
    onToggleLzOnly: () => void;
    onJumpReplies: () => void;
    onToggleBookmark: () => void;
    onScrollTop: () => void;
  }

  let {
    showBar,
    hasThread,
    tid,
    title,
    resolvedAccountId,
    replyBusy,
    replyOpen,
    sendingReplyPreview,
    failedReply,
    replyNeedsCaptcha,
    lzOnly,
    opDisplayReplyNum,
    isSaved,
    bookmarkBusy,
    showBackTop,
    onReply,
    onRetryFailed,
    onEditFailed,
    onDismissFailed,
    onDismissCaptcha,
    onOpenDraft,
    onToggleLzOnly,
    onJumpReplies,
    onToggleBookmark,
    onScrollTop,
  }: Props = $props();
</script>

<!-- 桌面端底部快捷回帖条 / 手机端拇指区快捷回帖条（加载态即同构占位，避免数据返回时视口高度突变） -->
{#if showBar}
  {#if replyBusy && !replyOpen && sendingReplyPreview}
    <div class="shrink-0 border-t border-line bg-sunken/85 px-4 py-1.5 text-xs text-ink-2 max-md:px-3">
      <div class="mx-auto flex {readingPrefs.threadWidthClass} items-center gap-2 max-md:max-w-none">
        <LoaderCircle size={13} class="shrink-0 animate-spin text-accent-text" />
        <span class="min-w-0 truncate">正在发送回复：{sendingReplyPreview}</span>
      </div>
    </div>
  {:else if failedReply && !replyOpen}
    <div class="shrink-0 border-t border-danger/30 bg-danger-soft/85 px-4 py-1.5 text-xs text-danger-text max-md:px-3">
      <div class="mx-auto flex {readingPrefs.threadWidthClass} items-center justify-between gap-2 max-md:max-w-none">
        <span class="min-w-0 truncate">{failedReply.error}</span>
        <div class="flex shrink-0 items-center gap-1.5">
          <button
            type="button"
            class="rounded-full border border-danger/40 bg-panel px-2.5 py-0.5 font-medium text-ink transition-colors hover:bg-hover"
            onclick={() => failedReply && onRetryFailed(failedReply)}
          >
            一键重试
          </button>
          <button
            type="button"
            class="rounded-full border border-line bg-panel px-2.5 py-0.5 text-ink-2 transition-colors hover:bg-hover"
            onclick={() => failedReply && onEditFailed(failedReply)}
          >
            编辑
          </button>
          <button
            type="button"
            class="flex size-5 items-center justify-center rounded-full text-danger-text/80 hover:bg-hover"
            aria-label="忽略失败回复"
            onclick={onDismissFailed}
          >
            <X size={12} />
          </button>
        </div>
      </div>
    </div>
  {/if}
  {#if replyNeedsCaptcha}
    <div class="shrink-0 border-t border-warn/30 bg-warn-soft/80 px-4 py-1.5 text-xs text-warn-text max-md:px-3">
      <div class="mx-auto flex {readingPrefs.threadWidthClass} items-center justify-between gap-2 max-md:max-w-none">
        <span class="min-w-0 truncate">当前回复需要完成安全验证</span>
        <div class="flex shrink-0 items-center gap-1.5">
          <button
            type="button"
            class="rounded-full border border-warn/40 bg-panel px-2.5 py-0.5 font-medium text-ink transition-colors hover:bg-hover"
            onclick={() => openWebUrl(webUrl.thread(tid), resolvedAccountId, title)}
          >
            前往网页完成验证
          </button>
          <button
            type="button"
            class="flex size-5 items-center justify-center rounded-full text-warn-text/80 hover:bg-hover"
            aria-label="关闭提示"
            onclick={onDismissCaptcha}
          >
            <X size={12} />
          </button>
        </div>
      </div>
    </div>
  {/if}
  <div
    data-testid="thread-quick-reply-bar"
    class="shrink-0 border-t border-line bg-panel/95 px-4 pt-2 pb-[calc(8px+env(safe-area-inset-bottom))] backdrop-blur-sm max-md:px-3"
  >
    <div class="mx-auto flex {readingPrefs.threadWidthClass} items-center gap-2 transition-[max-width] duration-200 max-md:max-w-none">
      <button
        type="button"
        class="flex h-10 min-w-0 flex-1 items-center gap-2 rounded-full border border-line bg-sunken/70 px-4 text-left text-sm text-ink-3 transition-colors hover:border-line-strong hover:text-ink disabled:opacity-60"
        disabled={!hasThread}
        onclick={onReply}
      >
        <MessageSquarePlus size={16} class="shrink-0" />
        <span class="truncate">写一条回复…</span>
      </button>
      <button
        type="button"
        data-testid="ai-draft-reply-btn"
        class="btn h-10 shrink-0 gap-1.5 px-3 text-xs max-md:hidden"
        disabled={!hasThread}
        onclick={onOpenDraft}
      >
        <Sparkles size={14} class="shrink-0" />AI 帮写
      </button>
      <button
        type="button"
        class="btn h-10 shrink-0 px-3.5 text-xs max-md:hidden {lzOnly ? 'bg-accent-soft text-accent-text' : ''}"
        disabled={!hasThread}
        onclick={onToggleLzOnly}
      >
        {lzOnly ? '看全部' : '只看楼主'}
      </button>
      <button
        type="button"
        class="hidden h-10 shrink-0 items-center gap-1 rounded-full px-2.5 text-xs font-medium text-ink-2 tabular-nums hover:bg-hover hover:text-ink disabled:opacity-60 max-md:inline-flex"
        disabled={!hasThread}
        aria-label="跳到回复区（共 {opDisplayReplyNum} 条回复）"
        onclick={onJumpReplies}
      >
        <MessageSquare size={18} />
        <span>{countText(opDisplayReplyNum)}</span>
      </button>
      <button
        type="button"
        class="inline-flex size-10 shrink-0 items-center justify-center rounded-full transition-colors hover:bg-hover disabled:opacity-60 {isSaved
          ? 'text-accent-text'
          : 'text-ink-2'}"
        disabled={!hasThread || bookmarkBusy}
        aria-label={isSaved ? '取消收藏' : '收藏帖子'}
        aria-pressed={isSaved}
        onclick={onToggleBookmark}
      >
        <Star size={19} class={isSaved ? 'fill-current' : ''} />
      </button>
    </div>
  </div>
{/if}
{#if showBackTop}
  <button
    type="button"
    class="btn fixed bottom-20 z-20 size-9 rounded-full p-0 shadow-pop transition-[right] duration-200 max-md:right-4 max-md:bottom-24"
    style:right={ui.mobile
      ? undefined
      : ui.drawerOpen
        ? `${(ui.profileQuery !== null && !ui.assistantOpen ? 460 : 400) + 24}px`
        : '1.5rem'}
    aria-label="返回顶部"
    title="返回顶部"
    onclick={onScrollTop}
  >
    <ArrowUp size={16} />
  </button>
{/if}
