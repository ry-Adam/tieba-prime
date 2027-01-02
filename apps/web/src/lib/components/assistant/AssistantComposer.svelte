<script lang="ts">
  import ArrowUp from 'lucide-svelte/icons/arrow-up';
  import ImagePlus from 'lucide-svelte/icons/image-plus';
  import Loader2 from 'lucide-svelte/icons/loader-2';
  import Square from 'lucide-svelte/icons/square';
  import X from 'lucide-svelte/icons/x';
  import { assistant } from '$lib/stores/assistant.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import type { AssistantReplyLength } from '$lib/types';
  import { isImeComposing } from '$lib/utils/keyboard';
  import { MAX_IMAGE_ATTACHMENTS, type PendingImageAttachment } from './mediaAttachments';

  const REPLY_LENGTH_OPTIONS: Array<{ value: AssistantReplyLength; label: string; title: string }> = [
    { value: 'short', label: '短聊', title: '简短口语（默认）：1–3 句随口接茬，不写报告' },
    { value: 'balanced', label: '适中', title: '自然适中：1–2 段展开重点' },
    { value: 'detailed', label: '详聊', title: '详细展开：不限制篇幅' },
  ];

  let {
    input = $bindable(''),
    box = $bindable<HTMLTextAreaElement | undefined>(undefined),
    fileInputEl = $bindable<HTMLInputElement | undefined>(undefined),
    contextCapsule,
    pendingImages,
    processingImages,
    needsModelSetup,
    canSend,
    onSubmit,
    onPaste,
    onFilePick,
    onRemoveImage,
    onStop,
  }: {
    input: string;
    box: HTMLTextAreaElement | undefined;
    fileInputEl: HTMLInputElement | undefined;
    contextCapsule: string | null;
    pendingImages: PendingImageAttachment[];
    processingImages: boolean;
    needsModelSetup: boolean;
    canSend: boolean;
    onSubmit: () => void;
    onPaste: (e: ClipboardEvent) => void;
    onFilePick: (e: Event) => void;
    onRemoveImage: (index: number) => void;
    onStop: () => void;
  } = $props();

  const supportsFieldSizing =
    typeof CSS !== 'undefined' && typeof CSS.supports === 'function' && CSS.supports('field-sizing', 'content');

  function syncComposerHeight(el: HTMLTextAreaElement | undefined = box) {
    if (!el || supportsFieldSizing) return;
    const maxPx = ui.shortViewport ? 80 : 160;
    el.style.height = 'auto';
    el.style.height = `${Math.min(el.scrollHeight, maxPx)}px`;
  }

  $effect(() => {
    void input;
    void ui.shortViewport;
    syncComposerHeight(box);
  });
</script>

<form
  class="shrink-0 border-t border-line px-3 py-3 pb-[calc(12px+env(safe-area-inset-bottom))]"
  onsubmit={(e) => {
    e.preventDefault();
    onSubmit();
  }}
>
  <input
    bind:this={fileInputEl}
    type="file"
    accept="image/*"
    multiple
    class="sr-only"
    onchange={onFilePick}
  />

  <div class="mb-2 flex items-center justify-between gap-2 px-1">
    <p class="min-w-0 truncate text-[11px] text-ink-3">{contextCapsule ?? ''}</p>
    <div
      class="inline-flex shrink-0 items-center rounded-full border border-line bg-sunken/80 p-0.5 text-[11px]"
      role="group"
      aria-label="回复篇幅"
      data-testid="assistant-reply-length"
    >
      {#each REPLY_LENGTH_OPTIONS as opt (opt.value)}
        <button
          type="button"
          class="rounded-full px-2 py-0.5 transition-colors {assistant.replyLength === opt.value
            ? 'bg-accent text-white font-medium'
            : 'text-ink-2 hover:text-ink'}"
          aria-pressed={assistant.replyLength === opt.value}
          title={opt.title}
          data-testid={`reply-length-${opt.value}`}
          onclick={() => void assistant.setReplyLength(opt.value)}
        >
          {opt.label}
        </button>
      {/each}
    </div>
  </div>

  {#if pendingImages.length > 0 || processingImages}
    <div class="mb-2 flex flex-wrap items-center gap-2 px-1">
      {#each pendingImages as img, idx (`${img.name}-${idx}`)}
        <div class="group relative h-14 w-14 shrink-0 rounded-lg border border-line bg-sunken">
          <button
            type="button"
            class="h-full w-full overflow-hidden rounded-lg"
            aria-label="预览图片 {img.name}"
            onclick={() =>
              (ui.lightbox = {
                images: pendingImages.map((x) => x.data_url),
                index: idx,
              })}
          >
            <img src={img.data_url} alt={img.name} class="h-full w-full object-cover" />
          </button>
          <button
            type="button"
            class="absolute -top-2 -right-2 z-10 flex min-h-7 min-w-7 items-center justify-center rounded-full bg-black/75 text-white shadow-sm transition hover:bg-black/90 pointer-coarse:min-h-9 pointer-coarse:min-w-9"
            aria-label="移除图片 {img.name}"
            onclick={(e) => {
              e.stopPropagation();
              onRemoveImage(idx);
            }}
          >
            <X size={12} />
          </button>
        </div>
      {/each}
      {#if processingImages}
        <span class="inline-flex items-center gap-1 text-xs text-ink-3">
          <Loader2 size={12} class="animate-spin" />正在处理图片…
        </span>
      {/if}
    </div>
  {/if}

  <div
    class="flex items-end gap-1.5 rounded-2xl border p-1.5 pl-2.5 transition-colors {needsModelSetup
      ? 'border-line/70 bg-sunken/70'
      : 'border-line bg-raised focus-within:border-accent'}"
  >
    <button
      type="button"
      class="btn btn-quiet btn-icon h-8 w-8 shrink-0 text-ink-2 hover:text-ink disabled:cursor-not-allowed disabled:opacity-40 max-md:size-9 pointer-coarse:size-9"
      aria-label="添加图片"
      title={pendingImages.length >= MAX_IMAGE_ATTACHMENTS ? `最多添加 ${MAX_IMAGE_ATTACHMENTS} 张图片` : '添加图片（支持粘贴截图）'}
      disabled={needsModelSetup || assistant.sending || processingImages || pendingImages.length >= MAX_IMAGE_ATTACHMENTS}
      onclick={() => fileInputEl?.click()}
    >
      <ImagePlus size={16} />
    </button>
    <textarea
      bind:this={box}
      bind:value={input}
      rows="1"
      aria-label="问助手"
      disabled={needsModelSetup}
      placeholder={needsModelSetup ? '请先配置模型接口后开始对话' : '问点什么，或粘贴截图提问'}
      class="field-sizing-content {ui.shortViewport ? 'max-h-20' : 'max-h-40'} min-h-8 min-w-0 flex-1 resize-none bg-transparent px-1.5 py-1 leading-6 outline-none disabled:cursor-not-allowed disabled:text-ink-3 pointer-coarse:min-h-10 pointer-coarse:py-2 pointer-coarse:text-[16px]"
      oninput={(e) => syncComposerHeight(e.currentTarget)}
      onpaste={onPaste}
      onkeydown={(e) => {
        if (e.key === 'Enter' && !e.shiftKey && !isImeComposing(e)) {
          e.preventDefault();
          onSubmit();
        }
      }}
    ></textarea>
    {#if assistant.sending}
      <button
        type="button"
        class="btn btn-icon h-8 w-8 shrink-0 bg-danger-soft text-danger-text hover:bg-danger/15 max-md:size-9 pointer-coarse:size-9"
        aria-label="停止生成"
        title="停止生成"
        data-testid="assistant-stop-btn"
        onclick={onStop}
      ><Square size={12} fill="currentColor" /></button>
    {:else}
      <button
        type="submit"
        class="btn btn-icon {needsModelSetup
          ? 'cursor-not-allowed border-line bg-sunken text-ink-3 opacity-60'
          : 'btn-primary'}"
        aria-label={needsModelSetup ? '请先配置模型接口' : '发送'}
        disabled={needsModelSetup || !canSend}
      ><ArrowUp size={16} /></button>
    {/if}
  </div>
</form>
