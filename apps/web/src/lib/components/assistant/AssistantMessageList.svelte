<script lang="ts">
  import ArrowUpRight from 'lucide-svelte/icons/arrow-up-right';
  import BookOpen from 'lucide-svelte/icons/book-open';
  import Check from 'lucide-svelte/icons/check';
  import ChevronDown from 'lucide-svelte/icons/chevron-down';
  import ChevronLeft from 'lucide-svelte/icons/chevron-left';
  import ChevronRight from 'lucide-svelte/icons/chevron-right';
  import Copy from 'lucide-svelte/icons/copy';
  import FileText from 'lucide-svelte/icons/file-text';
  import MessageSquare from 'lucide-svelte/icons/message-square';
  import Pencil from 'lucide-svelte/icons/pencil';
  import RotateCcw from 'lucide-svelte/icons/rotate-ccw';
  import ShieldAlert from 'lucide-svelte/icons/shield-alert';
  import Trash2 from 'lucide-svelte/icons/trash-2';
  import User from 'lucide-svelte/icons/user';
  import type { RpTextCleaner } from '$lib/api/assistant-rp';
  import { assistant } from '$lib/stores/assistant.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import { workspace } from '$lib/stores/workspace.svelte';
  import type { DeepLinkCard } from '$lib/types';
  import { parseAssistantThinking, type ThinkingDisplay } from '$lib/utils/assistant-thinking';
  import { uniqueKey } from '$lib/utils/dedupe';
  import { applyAiDisplayCleaners, triggeredLoreBadge } from '../ai/rp-display';
  import ConfirmCard from './ConfirmCard.svelte';
  import MarkdownText from './MarkdownText.svelte';
  import ToolTraceGroup from './ToolTraceGroup.svelte';

  const LINK_ICONS: Record<string, typeof FileText> = {
    thread: FileText,
    forum: MessageSquare,
    user: User,
    review: ShieldAlert,
    settings: ShieldAlert,
  };

  let {
    lastAssistantId,
    copiedMessageId,
    thinkingDisplay,
    cleaners = [],
    onCopyReply,
    onRegenerate,
    onRegenerateMessage,
    onEditMessage,
    onDeleteMessage,
    onSwipeMessage,
    onOpenLink,
    onRetryLast,
  }: {
    lastAssistantId: string | null;
    copiedMessageId: string | null;
    thinkingDisplay: ThinkingDisplay;
    cleaners?: RpTextCleaner[];
    onCopyReply: (messageId: string, content: string) => void;
    onRegenerate: () => void;
    onRegenerateMessage?: (messageId: string) => void;
    onEditMessage?: (messageId: string, content: string) => Promise<boolean> | boolean;
    onDeleteMessage?: (messageId: string, truncateAfter: boolean) => Promise<boolean> | boolean;
    onSwipeMessage?: (messageId: string, swipeIndex: number) => void;
    onOpenLink: (link: DeepLinkCard) => void;
    onRetryLast: () => void;
  } = $props();

  let editingId = $state<string | null>(null);
  let editDraft = $state('');
  let editBusy = $state(false);
  let confirmDeleteId = $state<string | null>(null);
  let expandedLoreId = $state<string | null>(null);

  function startEdit(id: string, content: string) {
    confirmDeleteId = null;
    editingId = id;
    editDraft = content;
  }

  async function saveEdit(id: string) {
    if (!onEditMessage || !editDraft.trim() || editBusy) return;
    editBusy = true;
    try {
      const ok = await onEditMessage(id, editDraft);
      if (ok !== false) editingId = null;
    } finally {
      editBusy = false;
    }
  }

  async function runDelete(id: string, truncateAfter: boolean) {
    confirmDeleteId = null;
    await onDeleteMessage?.(id, truncateAfter);
  }
</script>

{#each assistant.messages as message, __i (uniqueKey(message.id, __i))}
  {const depth = $derived(assistant.messages.length - 1 - __i)}
  {const isEditing = $derived(editingId === message.id)}
  {const isConfirmingDelete = $derived(confirmDeleteId === message.id)}
  {#if message.role === 'user'}
    {const msgImages = $derived(message.attachments ?? [])}
    <div class="group/msg mb-4 flex flex-col items-end gap-1">
      {#if msgImages.length > 0}
        <div class="flex max-w-[86%] flex-wrap justify-end gap-1.5">
          {#each msgImages as img, idx (uniqueKey(img.data_url.slice(0, 48), idx))}
            <button
              type="button"
              class="h-20 w-20 overflow-hidden rounded-xl border border-line bg-sunken transition hover:border-accent"
              aria-label="查看大图"
              onclick={() =>
                (ui.lightbox = {
                  images: msgImages.map((x) => x.data_url),
                  index: idx,
                })}
            >
              <img
                src={img.data_url}
                alt={img.name || '附带图片'}
                class="h-full w-full object-cover transition hover:scale-105"
              />
            </button>
          {/each}
        </div>
      {/if}

      {#if isEditing}
        <div class="w-full max-w-[92%] space-y-1.5 rounded-2xl border border-accent/50 bg-panel p-2">
          <textarea
            class="field min-h-20 w-full px-2.5 py-2 text-sm leading-relaxed"
            rows="3"
            bind:value={editDraft}
            aria-label="编辑消息"
          ></textarea>
          <div class="flex justify-end gap-1.5">
            <button type="button" class="btn btn-quiet h-7 px-2.5 text-xs" onclick={() => (editingId = null)}>取消</button>
            <button type="button" class="btn btn-primary h-7 px-3 text-xs" disabled={editBusy || !editDraft.trim()} onclick={() => void saveEdit(message.id)}>保存</button>
          </div>
        </div>
      {:else if message.content}
        <div class="max-w-[86%] rounded-2xl rounded-br-md bg-accent px-3.5 py-2 text-sm leading-relaxed whitespace-pre-wrap text-accent-ink">{message.content}</div>
      {/if}

      {#if !isEditing && (onEditMessage || onDeleteMessage)}
        <div class="flex items-center gap-0.5 opacity-0 transition-opacity focus-within:opacity-100 group-hover/msg:opacity-100 max-md:opacity-100">
          {#if isConfirmingDelete}
            <button
              type="button"
              class="rounded-md bg-danger-soft px-2 py-0.5 text-[11px] text-danger-text hover:opacity-90"
              onclick={() => void runDelete(message.id, false)}
            >仅删此条</button>
            {#if depth > 0}
              <button
                type="button"
                class="rounded-md bg-danger px-2 py-0.5 text-[11px] text-white hover:opacity-90"
                onclick={() => void runDelete(message.id, true)}
              >删至末尾</button>
            {/if}
            <button
              type="button"
              class="rounded-md px-1.5 py-0.5 text-[11px] text-ink-3 hover:text-ink"
              onclick={() => (confirmDeleteId = null)}
            >取消</button>
          {:else}
            {#if onEditMessage}
              <button
                type="button"
                class="inline-flex h-6 items-center gap-1 rounded-md px-1.5 text-[11px] text-ink-3 hover:bg-hover hover:text-ink max-md:min-h-8"
                aria-label="编辑"
                title="编辑"
                onclick={() => startEdit(message.id, message.content)}
              ><Pencil size={11} /></button>
            {/if}
            {#if onDeleteMessage}
              <button
                type="button"
                class="inline-flex h-6 items-center gap-1 rounded-md px-1.5 text-[11px] text-ink-3 hover:bg-hover hover:text-danger-text max-md:min-h-8"
                aria-label="删除"
                title="删除"
                onclick={() => (confirmDeleteId = message.id)}
              ><Trash2 size={11} /></button>
            {/if}
          {/if}
        </div>
      {/if}
    </div>
  {:else}
    {const isStreaming = $derived(assistant.streamingId === message.id)}
    {const reply = $derived(parseAssistantThinking(message.content, message.thinking, isStreaming))}
    {const traceSteps = $derived(message.tool_steps ?? [])}
    {const rawShown = $derived(
      assistant.revealing?.id === message.id
        ? reply.content.slice(0, assistant.revealing.length)
        : reply.content,
    )}
    {const displayContent = $derived(
      rawShown && cleaners.length > 0 ? applyAiDisplayCleaners(rawShown, cleaners, { depth }) : rawShown,
    )}
    {const isLastAssistant = $derived(message.id === lastAssistantId)}
    {const isCopied = $derived(copiedMessageId === message.id)}
    {const swipes = $derived(Array.isArray(message.swipes) ? message.swipes : [])}
    {const swipeCount = $derived(swipes.length)}
    {const swipeIdx = $derived(
      typeof message.swipe_index === 'number' && message.swipe_index >= 0 && message.swipe_index < swipeCount
        ? message.swipe_index
        : Math.max(0, swipeCount - 1),
    )}
    {const triggeredLore = $derived(Array.isArray(message.triggered_lore) ? message.triggered_lore : [])}
    {const loreExpanded = $derived(expandedLoreId === message.id)}
    <div class="group/msg mb-5 space-y-2">
      {#if thinkingDisplay !== 'hidden' && reply.thinking}
        {#key thinkingDisplay}
          <details class="rounded-xl border border-line bg-sunken/60 text-xs" open={thinkingDisplay === 'expanded' && isStreaming}>
            <summary class="flex cursor-pointer items-center gap-1.5 px-3 py-2 text-ink-3 select-none hover:text-ink-2">
              <ChevronDown size={13} class="shrink-0" />
              <span>{isStreaming && !reply.content.trim() ? '思考中…' : '已思考'}</span>
            </summary>
            <p class="border-t border-line/70 px-3 py-2 leading-relaxed whitespace-pre-wrap text-ink-2">{reply.thinking}</p>
          </details>
        {/key}
      {:else if thinkingDisplay === 'hidden' && isStreaming && !displayContent.trim() && !assistant.activeTool}
        <p class="motion-safe:animate-[breathe_1.6s_ease-in-out_infinite] text-xs text-ink-3">正在输入…</p>
      {/if}

      {#if traceSteps.length > 0 || (isStreaming && assistant.activeTool)}
        <ToolTraceGroup
          steps={traceSteps}
          streaming={isStreaming}
          activeLabel={isStreaming ? assistant.activeTool : null}
        />
      {/if}

      {#if isEditing}
        <div class="space-y-1.5 rounded-2xl border border-accent/50 bg-panel p-2.5">
          <textarea
            class="field min-h-24 w-full px-2.5 py-2 text-sm leading-relaxed"
            rows="4"
            bind:value={editDraft}
            aria-label="编辑回复"
          ></textarea>
          <div class="flex justify-end gap-1.5">
            <button type="button" class="btn btn-quiet h-7 px-2.5 text-xs" onclick={() => (editingId = null)}>取消</button>
            <button type="button" class="btn btn-primary h-7 px-3 text-xs" disabled={editBusy || !editDraft.trim()} onclick={() => void saveEdit(message.id)}>保存</button>
          </div>
        </div>
      {:else if displayContent.trim()}
        <div class="min-w-0">
          <MarkdownText content={displayContent} />
          {#if isStreaming}
            <span class="ml-0.5 inline-block h-3.5 w-1.5 animate-pulse rounded-xs bg-accent/80 align-middle" aria-hidden="true"></span>
          {/if}
        </div>
      {/if}

      {#if triggeredLore.length > 0 && !isStreaming}
        <div class="space-y-1">
          <button
            type="button"
            class="inline-flex items-center gap-1 rounded-full border border-line bg-sunken/70 px-2 py-0.5 text-[11px] text-ink-2 transition hover:border-accent/40 hover:text-ink"
            aria-expanded={loreExpanded}
            onclick={() => (expandedLoreId = loreExpanded ? null : message.id)}
          >
            <BookOpen size={11} class="shrink-0 text-accent-text" />
            <span>命中 {triggeredLore.length} 条世界书</span>
          </button>
          {#if loreExpanded}
            <div class="flex flex-wrap gap-1 rounded-lg border border-line bg-sunken/40 p-2">
              {#each triggeredLore as item, li (uniqueKey(item.entry_id ?? item.id ?? item.title, li))}
                {const badge = $derived(triggeredLoreBadge(item))}
                <span
                  class="inline-flex items-center gap-1 rounded border border-line bg-panel px-1.5 py-0.5 text-[10px] text-ink-2"
                  title={badge.detail ? `${badge.label} · ${badge.detail}` : badge.label}
                >
                  <span>{badge.dot}</span>
                  <span>{item.title}</span>
                  {#if badge.dot === '🟣' || badge.detail}
                    <span class="rounded px-1 text-[9px] tabular-nums {badge.dot === '🟣' ? 'bg-accent-soft text-accent-text' : 'bg-sunken text-ink-3'}">
                      {badge.label}{badge.detail ? ` ${badge.detail}` : ''}
                    </span>
                  {/if}
                </span>
              {/each}
            </div>
          {/if}
        </div>
      {/if}

      {#if message.deep_links?.length}
        <div class="flex flex-wrap gap-1.5">
          {#each message.deep_links as link, __li (uniqueKey(`${link.kind}:${link.label}`, __li))}
            {const Icon = $derived(LINK_ICONS[link.kind] ?? FileText)}
            <button
              type="button"
              class="flex max-w-full items-center gap-2 rounded-lg border border-line bg-raised px-2.5 py-1.5 text-left text-xs transition hover:border-accent/50 hover:bg-hover"
              onclick={() => onOpenLink(link)}
            >
              <Icon size={14} class="shrink-0 text-accent-text" />
              <span class="min-w-0 flex-1">
                <span class="block truncate font-medium text-ink">{link.label}</span>
                {#if link.subtitle}
                  <span class="block truncate text-[11px] text-ink-3">{link.subtitle}</span>
                {/if}
              </span>
              <ArrowUpRight size={13} class="shrink-0 text-ink-3" />
            </button>
          {/each}
        </div>
      {/if}

      {#each message.confirm_cards as card, __ci (uniqueKey(card.token, __ci))}
        <ConfirmCard {card} />
      {/each}

      {#if !isStreaming && !isEditing && reply.content.trim()}
        <div
          class="flex flex-wrap items-center gap-1 pt-0.5 transition-opacity {isLastAssistant || swipeCount > 1 || isConfirmingDelete
            ? 'opacity-100'
            : 'opacity-0 focus-within:opacity-100 group-hover/msg:opacity-100 max-md:opacity-100'}"
        >
          {#if swipeCount > 1 && onSwipeMessage}
            <div class="mr-1 inline-flex items-center gap-0.5 rounded-full border border-line bg-panel px-1 py-0.5 text-[11px] text-ink-2 tabular-nums">
              <button
                type="button"
                class="flex size-5 items-center justify-center rounded-full hover:bg-hover disabled:opacity-30"
                aria-label="上一版回复"
                disabled={swipeIdx <= 0 || assistant.sending}
                onclick={() => onSwipeMessage(message.id, swipeIdx - 1)}
              ><ChevronLeft size={12} /></button>
              <span class="px-1">{swipeIdx + 1}/{swipeCount}</span>
              <button
                type="button"
                class="flex size-5 items-center justify-center rounded-full hover:bg-hover disabled:opacity-30"
                aria-label="下一版回复"
                disabled={swipeIdx >= swipeCount - 1 || assistant.sending}
                onclick={() => onSwipeMessage(message.id, swipeIdx + 1)}
              ><ChevronRight size={12} /></button>
            </div>
          {/if}

          {#if isConfirmingDelete}
            <button
              type="button"
              class="rounded-md bg-danger-soft px-2 py-0.5 text-[11px] text-danger-text hover:opacity-90"
              onclick={() => void runDelete(message.id, false)}
            >仅删此条</button>
            {#if depth > 0}
              <button
                type="button"
                class="rounded-md bg-danger px-2 py-0.5 text-[11px] text-white hover:opacity-90"
                onclick={() => void runDelete(message.id, true)}
              >删至末尾</button>
            {/if}
            <button
              type="button"
              class="rounded-md px-1.5 py-0.5 text-[11px] text-ink-3 hover:text-ink"
              onclick={() => (confirmDeleteId = null)}
            >取消</button>
          {:else}
            <button
              type="button"
              class="inline-flex h-6 items-center gap-1 rounded-md px-1.5 text-[11px] text-ink-3 transition hover:bg-hover hover:text-ink max-md:min-h-8 max-md:px-2 pointer-coarse:min-h-9 pointer-coarse:px-2.5"
              aria-label="复制回复"
              title="复制回复"
              onclick={() => onCopyReply(message.id, reply.content)}
            >
              {#if isCopied}
                <Check size={12} class="text-ok-text" />
                <span>已复制</span>
              {:else}
                <Copy size={12} />
                <span>复制</span>
              {/if}
            </button>
            {#if onEditMessage}
              <button
                type="button"
                class="inline-flex h-6 items-center gap-1 rounded-md px-1.5 text-[11px] text-ink-3 transition hover:bg-hover hover:text-ink max-md:min-h-8 max-md:px-2 pointer-coarse:min-h-9 pointer-coarse:px-2.5"
                aria-label="编辑回复"
                title="编辑"
                onclick={() => startEdit(message.id, reply.content)}
              >
                <Pencil size={12} />
                <span>编辑</span>
              </button>
            {/if}
            {#if isLastAssistant || onRegenerateMessage}
              <button
                type="button"
                class="inline-flex h-6 items-center gap-1 rounded-md px-1.5 text-[11px] text-ink-3 transition hover:bg-hover hover:text-ink disabled:opacity-40 max-md:min-h-8 max-md:px-2 pointer-coarse:min-h-9 pointer-coarse:px-2.5"
                aria-label="重新生成"
                title="重新生成"
                disabled={assistant.sending}
                onclick={() => (onRegenerateMessage ? onRegenerateMessage(message.id) : onRegenerate())}
              >
                <RotateCcw size={12} />
                <span>重生成</span>
              </button>
            {/if}
            {#if onDeleteMessage}
              <button
                type="button"
                class="inline-flex h-6 items-center gap-1 rounded-md px-1.5 text-[11px] text-ink-3 transition hover:bg-hover hover:text-danger-text max-md:min-h-8 max-md:px-2 pointer-coarse:min-h-9 pointer-coarse:px-2.5"
                aria-label="删除回复"
                title="删除"
                onclick={() => (confirmDeleteId = message.id)}
              >
                <Trash2 size={12} />
              </button>
            {/if}
          {/if}
        </div>
      {/if}
    </div>
  {/if}
{/each}

{#if assistant.sending && !assistant.streamingId}
  <div class="mb-3">
    <ToolTraceGroup steps={[]} streaming={true} activeLabel={assistant.activeTool} />
  </div>
  {#if !assistant.activeTool}
    <p class="animate-[breathe_1.6s_ease-in-out_infinite] text-sm text-ink-3">{thinkingDisplay === 'hidden' ? '正在输入…' : '正在思考…'}</p>
  {/if}
{/if}

{#if assistant.error}
  <div class="rounded-xl bg-danger-soft px-3.5 py-2.5 text-sm text-danger-text" role="alert">
    <p>{assistant.error}</p>
    <div class="mt-2 flex gap-3">
      <button type="button" class="underline" onclick={onRetryLast}>重试</button>
      {#if assistant.error.includes('模型') || assistant.error.includes('密钥') || assistant.error.includes('未配置')}
        <button
          type="button"
          class="min-h-9 underline"
          onclick={() => {
            workspace.openSettings('models');
            if (!ui.dockDrawer) ui.assistantOpen = false;
          }}>去设置模型</button
        >
      {/if}
    </div>
  </div>
{/if}
