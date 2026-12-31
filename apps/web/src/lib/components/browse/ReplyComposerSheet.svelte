<script lang="ts" module>
  export interface ReplyTarget {
    mode: 'thread' | 'floor' | 'comment';
    authorName?: string;
    floor?: number;
    pid?: number;
    replyUid?: number;
    excerpt?: string;
  }
</script>

<script lang="ts">
  import { tick } from 'svelte';
  import AlertCircle from 'lucide-svelte/icons/alert-circle';
  import AtSign from 'lucide-svelte/icons/at-sign';
  import LoaderCircle from 'lucide-svelte/icons/loader-circle';
  import Smile from 'lucide-svelte/icons/smile';
  import X from 'lucide-svelte/icons/x';
  import { ui } from '$lib/stores/ui.svelte';
  import { EMOJI_PICKER_PRESETS } from '$lib/utils/emoticons';
  import { isImeComposing, lockScrollBleed } from '$lib/utils/keyboard';
  import TiebaEmoticon from './TiebaEmoticon.svelte';

  let {
    open,
    target = { mode: 'thread' },
    busy = false,
    errorText = null,
    initialText = '',
    onclose,
    onsubmit,
    ondraftchange,
  }: {
    open: boolean;
    target?: ReplyTarget;
    busy?: boolean;
    errorText?: string | null;
    initialText?: string;
    onclose: () => void;
    onsubmit: (content: string) => Promise<void> | void;
    ondraftchange?: (text: string) => void;
  } = $props();

  const id = $props.id();
  let dialog = $state<HTMLDialogElement>();
  let textareaEl = $state<HTMLTextAreaElement>();
  let draft = $state('');
  let showAllEmoticons = $state(false);
  let wasOpen = false;

  const trimmed = $derived(draft.trim());
  const charCount = $derived(draft.length);
  const canSubmit = $derived(!busy && trimmed.length > 0);

  const placeholder = $derived(
    target.mode !== 'thread' && target.authorName
      ? `回复 ${target.authorName}`
      : '写一条友善的回复…',
  );

  const replyPrefix = $derived.by(() => {
    if (target.mode === 'thread') return '';
    const floorPart = target.floor ? `第${target.floor}楼` : '';
    const namePart = target.authorName ?? '';
    const who = [floorPart, namePart].filter(Boolean).join(' ');
    return who ? `回复 ${who}` : '回复层主';
  });

  const showReplyContext = $derived(
    target.mode !== 'thread' && Boolean(target.excerpt?.trim() || target.authorName || target.floor),
  );

  const close = () => {
    if (!busy) {
      ondraftchange?.(draft);
      onclose();
    }
  };

  $effect(() => {
    if (!open || !dialog) {
      wasOpen = false;
      return;
    }
    const el = dialog;
    if (!wasOpen) {
      wasOpen = true;
      draft = initialText;
      showAllEmoticons = false;
    }
    if (!el.open) el.showModal();
    const release = ui.pushLayer(id, close);

    let cancelled = false;
    void tick().then(() => {
      if (cancelled || !textareaEl) return;
      textareaEl.focus();
      const len = textareaEl.value.length;
      textareaEl.setSelectionRange(len, len);
    });

    return () => {
      cancelled = true;
      wasOpen = false;
      release();
      if (el.open) el.close();
    };
  });

  async function insertAtCursor(snippet: string) {
    if (busy) return;
    if (!textareaEl) {
      draft += snippet;
      ondraftchange?.(draft);
      return;
    }
    const start = textareaEl.selectionStart ?? draft.length;
    const end = textareaEl.selectionEnd ?? draft.length;
    draft = draft.slice(0, start) + snippet + draft.slice(end);
    ondraftchange?.(draft);
    const nextPos = start + snippet.length;
    await tick();
    textareaEl.focus();
    textareaEl.setSelectionRange(nextPos, nextPos);
  }

  function handleKeydown(e: KeyboardEvent) {
    if (isImeComposing(e)) return;
    if ((e.metaKey || e.ctrlKey) && e.key === 'Enter' && canSubmit) {
      e.preventDefault();
      void handleSubmit();
    }
  }

  async function handleSubmit() {
    if (!canSubmit) return;
    await onsubmit(trimmed);
  }
</script>

{#if open}
  <dialog
    bind:this={dialog}
    aria-labelledby="{id}-title"
    data-testid="reply-composer-sheet"
    class="vv-dialog-sheet mx-auto mt-auto mb-0 w-full max-w-[680px] flex-col overflow-hidden rounded-t-2xl border border-b-0 border-line bg-panel p-0 text-ink shadow-pop outline-none open:flex animate-[sheet-in_.2s_cubic-bezier(.2,.8,.2,1)] md:mb-4 md:w-[min(640px,calc(100vw-32px))] md:rounded-2xl md:border-b dark:ring-1 dark:ring-white/[0.06]"
    style:max-height={ui.shortViewport || ui.imeInset > 0 ? 'calc(var(--vvh, 100dvh) - 6px)' : undefined}
    {@attach lockScrollBleed}
    oncancel={(e) => {
      e.preventDefault();
      close();
    }}
    onpointerdown={(e) => {
      if (e.target === dialog) close();
    }}
  >
    <!-- 移动端拖拽把手视觉提示 -->
    {#if !ui.shortViewport}
      <div class="flex shrink-0 justify-center pt-2 pb-0.5 md:hidden" aria-hidden="true">
        <span class="h-1 w-9 rounded-full bg-line-strong/80"></span>
      </div>
    {/if}

    <!-- 顶栏：居中标题，左侧关闭 -->
    <header class="grid shrink-0 grid-cols-[44px_1fr_44px] items-center border-b border-line/70 px-2 {ui.shortViewport ? 'py-1' : 'py-2'}">
      <button
        type="button"
        class="btn btn-quiet btn-icon mx-auto size-9 rounded-full text-ink-2 hover:text-ink"
        aria-label="关闭"
        disabled={busy}
        onclick={close}
      >
        <X size={18} />
      </button>
      <h2 id="{id}-title" class="truncate text-center text-[15px] font-semibold text-ink">发表评论</h2>
      <div aria-hidden="true"></div>
    </header>

    <div class="scroll-y flex min-h-0 flex-1 flex-col gap-2.5 overflow-y-auto px-4 pt-2.5 pb-2">
      <!-- 回复楼层/楼中楼单行引用预览 -->
      {#if showReplyContext}
        <div
          class="shrink-0 truncate rounded-lg bg-sunken px-3 py-1.5 text-xs text-ink-3"
          title={target.excerpt ? `${replyPrefix}：${target.excerpt}` : replyPrefix}
        >
          <span class="font-medium text-ink-2">{replyPrefix}</span>{#if target.excerpt?.trim()}<span>：{target.excerpt.trim()}</span>{/if}
        </div>
      {/if}

      <!-- 快捷贴吧表情横条（展开完整面板时隐藏，避免同一组表情双排重复） -->
      {#if !showAllEmoticons}
        <div
          class="no-bar flex shrink-0 items-center gap-1 overflow-x-auto py-0.5"
          role="toolbar"
          aria-label="常用贴吧表情"
        >
          {#each EMOJI_PICKER_PRESETS as item (item.code)}
            <button
              type="button"
              class="inline-flex size-9 shrink-0 items-center justify-center rounded-xl transition-colors hover:bg-hover active:scale-95 disabled:opacity-50"
              title={item.name}
              aria-label="插入表情 {item.name}"
              disabled={busy}
              onclick={() => void insertAtCursor(item.code)}
            >
              <TiebaEmoticon name={item.name} sizeClass="size-6" />
            </button>
          {/each}
        </div>
      {/if}

      <!-- 输入区 -->
      <div class="relative shrink-0">
        <textarea
          bind:this={textareaEl}
          rows={ui.shortViewport || showAllEmoticons ? 2 : 4}
          class="field {showAllEmoticons
            ? ui.shortViewport
              ? 'min-h-[60px] max-h-[20dvh]'
              : 'min-h-[76px] max-h-[24dvh]'
            : ui.shortViewport
              ? 'min-h-[72px] max-h-[28dvh]'
              : 'min-h-[108px] max-h-[34dvh]'} w-full resize-none rounded-xl border-line bg-sunken/70 px-3.5 py-2.5 pr-16 text-[15px] leading-relaxed text-ink placeholder:text-ink-3 focus:bg-panel max-md:text-base pointer-coarse:text-base"
          {placeholder}
          disabled={busy}
          bind:value={draft}
          oninput={() => ondraftchange?.(draft)}
          onkeydown={handleKeydown}
          aria-label="评论内容"
          data-testid="reply-composer-textarea"
        ></textarea>
        <span
          class="pointer-events-none absolute right-3 bottom-2 text-[11px] text-ink-3 tabular-nums"
          aria-live="polite"
        >
          {charCount > 0 ? `${charCount} 字` : ui.compactMobile || ui.touchDevice ? '' : '⌘/Ctrl+Enter'}
        </span>
      </div>

      <!-- 错误提示 -->
      {#if errorText}
        <div
          class="flex shrink-0 items-start gap-2 rounded-xl border border-danger/30 bg-danger-soft px-3 py-2 text-xs leading-relaxed text-danger-text"
          role="alert"
        >
          <AlertCircle size={14} class="mt-0.5 shrink-0" />
          <span class="min-w-0 flex-1">{errorText}</span>
        </div>
      {/if}

      <!-- 展开后的完整 24 个经典贴吧表情网格（短视口下可滚动，不挤压底部发表条） -->
      {#if showAllEmoticons}
        <div
          class="grid max-h-[32dvh] shrink-0 grid-cols-6 gap-1.5 overflow-y-auto rounded-xl border border-line/70 bg-sunken/60 p-2 sm:grid-cols-8"
          role="listbox"
          aria-label="全部经典贴吧表情"
        >
          {#each EMOJI_PICKER_PRESETS as item (item.code)}
            <button
              type="button"
              class="inline-flex h-10 items-center justify-center rounded-lg transition-colors hover:bg-panel active:scale-95 disabled:opacity-50"
              title={item.name}
              aria-label="插入表情 {item.name}"
              disabled={busy}
              onclick={() => void insertAtCursor(item.code)}
            >
              <TiebaEmoticon name={item.name} sizeClass="size-6" />
            </button>
          {/each}
        </div>
      {/if}
    </div>

    <!-- 底部操作条：固定于滚动区外，确保软键盘半屏或展开表情时始终可见可点 -->
    <div class="flex shrink-0 items-center justify-between gap-2 border-t border-line/60 px-4 pt-2 pb-[max(10px,env(safe-area-inset-bottom))]">
      <div class="flex items-center gap-1">
        <button
          type="button"
          class="inline-flex size-9 items-center justify-center rounded-full transition-colors {showAllEmoticons
            ? 'bg-accent-soft text-accent-text'
            : 'text-ink-2 hover:bg-hover hover:text-ink'}"
          aria-label={showAllEmoticons ? '收起表情面板' : '展开全部表情'}
          aria-pressed={showAllEmoticons}
          disabled={busy}
          onclick={() => (showAllEmoticons = !showAllEmoticons)}
        >
          <Smile size={20} />
        </button>
        <button
          type="button"
          class="inline-flex size-9 items-center justify-center rounded-full text-ink-2 transition-colors hover:bg-hover hover:text-ink disabled:opacity-50"
          aria-label="提及用户"
          title="插入 @"
          disabled={busy}
          onclick={() => void insertAtCursor('@')}
        >
          <AtSign size={19} />
        </button>
      </div>

      <button
        type="button"
        class="inline-flex h-9 min-w-[78px] shrink-0 items-center justify-center gap-1.5 rounded-full bg-accent px-5 text-sm font-medium text-accent-ink transition-colors hover:brightness-105 active:scale-[0.98] disabled:cursor-not-allowed disabled:border disabled:border-line disabled:bg-sunken disabled:text-ink-3 disabled:hover:brightness-100"
        disabled={!canSubmit}
        data-testid="reply-composer-submit"
        onclick={() => void handleSubmit()}
      >
        {#if busy}
          <LoaderCircle size={14} class="animate-spin" />
          <span>发表中…</span>
        {:else}
          <span>发表</span>
        {/if}
      </button>
    </div>
  </dialog>
{/if}
