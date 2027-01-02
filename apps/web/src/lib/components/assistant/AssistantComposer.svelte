<script lang="ts">
  import { tick } from 'svelte';
  import ArrowUp from 'lucide-svelte/icons/arrow-up';
  import ImagePlus from 'lucide-svelte/icons/image-plus';
  import Loader2 from 'lucide-svelte/icons/loader-2';
  import Mic from 'lucide-svelte/icons/mic';
  import Square from 'lucide-svelte/icons/square';
  import X from 'lucide-svelte/icons/x';
  import { isMobileShell } from '$lib/mobile-bridge';
  import { assistant } from '$lib/stores/assistant.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import { isImeComposing } from '$lib/utils/keyboard';
  import {
    createVoiceRecorder,
    formatRecordingDuration,
    hasBrowserSpeechRecognition,
    hasMediaRecorderSupport,
    mergeTranscriptText,
    resolveVoiceEngine,
    type VoiceEngine,
    type VoiceInputMode,
    type VoicePhase,
  } from '$lib/utils/voice-input';
  import { MAX_IMAGE_ATTACHMENTS, type PendingImageAttachment } from './mediaAttachments';

  let {
    input = $bindable(''),
    box = $bindable<HTMLTextAreaElement | undefined>(undefined),
    fileInputEl = $bindable<HTMLInputElement | undefined>(undefined),
    contextCapsule,
    pendingImages,
    processingImages,
    needsModelSetup,
    canSend,
    voiceMode = 'auto',
    voiceAutoSend = false,
    sttProviderId = null,
    sttModel = null,
    activeProviderProtocol = null,
    enabledProtocols = [],
    onSubmit,
    onPaste,
    onFilePick,
    onRemoveImage,
    onStop,
    onFocusInput,
    onVoiceError,
  }: {
    input: string;
    box: HTMLTextAreaElement | undefined;
    fileInputEl: HTMLInputElement | undefined;
    contextCapsule: string | null;
    pendingImages: PendingImageAttachment[];
    processingImages: boolean;
    needsModelSetup: boolean;
    canSend: boolean;
    voiceMode?: VoiceInputMode;
    voiceAutoSend?: boolean;
    sttProviderId?: string | null;
    sttModel?: string | null;
    activeProviderProtocol?: string | null;
    enabledProtocols?: string[];
    onSubmit: () => void;
    onPaste: (e: ClipboardEvent) => void;
    onFilePick: (e: Event) => void;
    onRemoveImage: (index: number) => void;
    onStop: () => void;
    onFocusInput?: () => void;
    onVoiceError?: (message: string) => void;
  } = $props();

  const supportsFieldSizing =
    typeof CSS !== 'undefined' && typeof CSS.supports === 'function' && CSS.supports('field-sizing', 'content');

  const voiceRecorder = createVoiceRecorder();
  let voicePhase = $state<VoicePhase>('idle');
  let voiceEngine = $state<VoiceEngine>('cloud');
  let voiceElapsedMs = $state(0);
  let voiceInterim = $state('');

  const isMobileNativeSpeech = $derived(voiceEngine === 'native' && isMobileShell());

  function reportVoiceError(message: string) {
    if (!message) return;
    if (onVoiceError) onVoiceError(message);
    else ui.toast(message, 'danger');
  }

  function startVoice() {
    if (voicePhase !== 'idle' || needsModelSetup || assistant.sending || processingImages) return;
    const engine = resolveVoiceEngine({
      mode: voiceMode,
      sttProviderId,
      assistantProviderProtocol: activeProviderProtocol,
      enabledProtocols,
      isMobileShell: isMobileShell(),
      hasBrowserSpeech: hasBrowserSpeechRecognition(),
      hasMediaRecorder: hasMediaRecorderSupport(),
    });
    voiceEngine = engine;
    voiceInterim = '';
    voiceElapsedMs = 0;

    void voiceRecorder.start({
      engine,
      language: 'zh-CN',
      providerId: sttProviderId,
      model: sttModel,
      onPhaseChange: (phase) => {
        voicePhase = phase;
        if (phase === 'idle') voiceInterim = '';
      },
      onInterim: (text) => {
        voiceInterim = text;
      },
      onResult: (result) => {
        if (!result.text) return;
        input = mergeTranscriptText(input, result.text);
        void tick().then(() => {
          syncComposerHeight(box);
          if (voiceAutoSend && !assistant.sending && !needsModelSetup && input.trim()) {
            onSubmit();
          } else {
            box?.focus();
          }
        });
      },
      onError: reportVoiceError,
    });
  }

  function stopVoice() {
    if (voicePhase !== 'recording') return;
    void voiceRecorder.stop();
  }

  function cancelVoice() {
    voiceRecorder.cancel();
    voiceInterim = '';
    voiceElapsedMs = 0;
  }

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

  $effect(() => {
    if (voicePhase !== 'recording') return;
    const startedAt = Date.now();
    voiceElapsedMs = 0;
    const timer = setInterval(() => {
      voiceElapsedMs = Date.now() - startedAt;
    }, 500);
    return () => clearInterval(timer);
  });

  $effect(() => {
    return () => {
      voiceRecorder.dispose();
    };
  });
</script>

<form
  class="shrink-0 border-t border-line px-3 py-3 pb-[calc(12px+env(safe-area-inset-bottom))]"
  onsubmit={(e) => {
    e.preventDefault();
    if (voicePhase !== 'idle') return;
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

  {#if contextCapsule}
    <p class="mb-2 truncate px-1 text-[11px] text-ink-3">{contextCapsule}</p>
  {/if}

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

  {#if voicePhase === 'recording'}
    <div
      class="mb-2 flex items-center gap-2 rounded-xl border border-danger/30 bg-danger-soft/60 px-2.5 py-1.5 text-xs text-danger-text"
      role="status"
      aria-live="polite"
      data-testid="voice-status-bar"
    >
      <span class="h-2 w-2 shrink-0 animate-pulse rounded-full bg-danger" aria-hidden="true"></span>
      <span class="min-w-0 flex-1 truncate tabular-nums">
        {#if voiceEngine === 'cloud'}
          正在录音 {formatRecordingDuration(voiceElapsedMs)}
        {:else}
          {voiceInterim || '正在听写…'}
        {/if}
      </span>
      <button
        type="button"
        class="inline-flex min-h-6 shrink-0 items-center gap-1 rounded-md px-2 py-0.5 text-xs font-medium text-ink-2 transition-colors hover:bg-hover hover:text-ink"
        aria-label="取消录音"
        data-testid="voice-cancel-btn"
        onclick={cancelVoice}
      >
        <X size={12} />取消
      </button>
      {#if !isMobileNativeSpeech}
        <button
          type="button"
          class="inline-flex min-h-6 shrink-0 items-center gap-1 rounded-md bg-danger px-2 py-0.5 text-xs font-medium text-white transition-opacity hover:opacity-90"
          aria-label="完成录音"
          data-testid="voice-finish-btn"
          onclick={stopVoice}
        >
          <Square size={10} fill="currentColor" />完成
        </button>
      {/if}
    </div>
  {:else if voicePhase === 'transcribing'}
    <div
      class="mb-2 flex items-center gap-2 rounded-xl border border-accent/30 bg-accent-soft/60 px-2.5 py-1.5 text-xs text-accent-text"
      role="status"
      aria-live="polite"
      data-testid="voice-status-bar"
    >
      <Loader2 size={12} class="shrink-0 animate-spin" />
      <span class="min-w-0 flex-1 truncate">转写中…</span>
      <button
        type="button"
        class="inline-flex min-h-6 shrink-0 items-center gap-1 rounded-md px-2 py-0.5 text-xs font-medium text-ink-2 transition-colors hover:bg-hover hover:text-ink"
        aria-label="取消转写"
        data-testid="voice-cancel-btn"
        onclick={cancelVoice}
      >
        <X size={12} />取消
      </button>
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
      disabled={needsModelSetup || assistant.sending || processingImages || voicePhase !== 'idle' || pendingImages.length >= MAX_IMAGE_ATTACHMENTS}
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
      onfocus={() => onFocusInput?.()}
      onkeydown={(e) => {
        if (e.key === 'Enter' && !e.shiftKey && !isImeComposing(e)) {
          e.preventDefault();
          if (voicePhase === 'idle') onSubmit();
        }
      }}
    ></textarea>
    {#if voicePhase === 'recording'}
      <button
        type="button"
        class="btn btn-icon h-8 w-8 shrink-0 bg-danger-soft text-danger-text hover:bg-danger/15 max-md:size-9 pointer-coarse:size-9"
        aria-label={isMobileNativeSpeech ? '取消听写' : '停止录音'}
        title={isMobileNativeSpeech ? '取消听写' : '停止录音'}
        data-testid="assistant-voice-btn"
        onclick={isMobileNativeSpeech ? cancelVoice : stopVoice}
      ><Square size={12} fill="currentColor" /></button>
    {:else if voicePhase === 'transcribing'}
      <button
        type="button"
        class="btn btn-quiet btn-icon h-8 w-8 shrink-0 text-accent-text disabled:cursor-not-allowed disabled:opacity-70 max-md:size-9 pointer-coarse:size-9"
        aria-label="转写中"
        title="转写中…"
        data-testid="assistant-voice-btn"
        disabled
      ><Loader2 size={15} class="animate-spin" /></button>
    {:else}
      <button
        type="button"
        class="btn btn-quiet btn-icon h-8 w-8 shrink-0 text-ink-2 hover:text-ink disabled:cursor-not-allowed disabled:opacity-40 max-md:size-9 pointer-coarse:size-9"
        aria-label="语音输入"
        title="语音输入"
        data-testid="assistant-voice-btn"
        disabled={needsModelSetup || assistant.sending || processingImages}
        onclick={startVoice}
      ><Mic size={16} /></button>
    {/if}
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
        disabled={needsModelSetup || !canSend || voicePhase !== 'idle'}
      ><ArrowUp size={16} /></button>
    {/if}
  </div>
</form>
