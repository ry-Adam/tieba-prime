<script lang="ts">
  import { tick, untrack } from 'svelte';
  import { api, errorText } from '$lib/api';
  import { openDeepLink } from '$lib/actions';
  import { assistantRp } from '$lib/stores/assistant-rp.svelte';
  import { assistant } from '$lib/stores/assistant.svelte';
  import { data } from '$lib/stores/data.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import { workspace } from '$lib/stores/workspace.svelte';
  import type { DeepLinkCard, JsonValue } from '$lib/types';
  import { characterOption } from '../ai/rp-display';
  import AssistantComposer from './AssistantComposer.svelte';
  import AssistantEmptyState from './AssistantEmptyState.svelte';
  import AssistantHeader, { type AssistantView } from './AssistantHeader.svelte';
  import AssistantHistoryPanel from './AssistantHistoryPanel.svelte';
  import AssistantMemoryPanel from './AssistantMemoryPanel.svelte';
  import { parseAssistantThinking, resolveThinkingDisplay } from '$lib/utils/assistant-thinking';
  import type { AssistantConfigWithVoice, VoiceInputMode } from '$lib/utils/voice-input';
  import AssistantMessageList from './AssistantMessageList.svelte';
  import AssistantRpPanel from './AssistantRpPanel.svelte';
  import { copyText } from './clipboard';
  import {
    extractClipboardImages,
    MAX_IMAGE_ATTACHMENTS,
    processImageFiles,
    toImagePayloads,
    type PendingImageAttachment,
  } from './mediaAttachments';

  let view = $state<AssistantView>('chat');
  let rpTarget = $state<typeof ui.assistantRpTarget>(null);
  let input = $state('');
  let box = $state<HTMLTextAreaElement>();
  let fileInputEl = $state<HTMLInputElement>();
  let scroller = $state<HTMLElement>();
  let stick = $state(true);

  // 软键盘 / 输入框改变聊天视口高度时的滚动锚定
  let lastScrollerHeight = 0;
  let suppressUnstickUntil = 0;
  let focusPinUntil = 0;
  let focusPinFrame = 0;
  let focusPinTimers: ReturnType<typeof setTimeout>[] = [];
  let resizeFrame = 0;

  let pendingImages = $state<PendingImageAttachment[]>([]);
  let processingImages = $state(false);
  let copiedMessageId = $state<string | null>(null);
  let copyTimer: ReturnType<typeof setTimeout> | null = null;

  const contextCapsule = $derived.by(() => {
    if (ui.profileQuery !== null && ui.activeProfile) {
      const suffix = ui.activeProfile.is_self ? '（本人）' : '';
      return `当前上下文：个人资料 · ${ui.activeProfile.display_name}${suffix}`;
    }
    const a = workspace.active;
    if (a.kind === 'thread') return `当前上下文：${a.title || `帖子 #${a.tid}`}`;
    if (a.kind === 'forum') return `当前上下文：${a.fname || `贴吧 #${a.fid}`}`;
    if (a.kind === 'page' && a.page === 'mine') {
      const me = data.defaultAccount;
      const meName = me?.nick_name || me?.user_name || '';
      return meName ? `当前上下文：我的（${meName}）` : '当前上下文：我的';
    }
    return null;
  });

  function isLocalEndpoint(url: string): boolean {
    try {
      const host = new URL(url).hostname;
      return host === 'localhost' || host === '127.0.0.1' || host === '[::1]';
    } catch {
      return false;
    }
  }

  const hasUsableProvider = $derived(
    data.providers.value.some((p) => {
      if (!p.enabled) return false;
      const base = p.base_url.trim();
      if (!base || !p.model_name.trim()) return false;
      // 本地模型接口（如 Ollama 或本机兼容端点）无需密钥即可使用
      return p.has_api_key || p.protocol === 'ollama' || isLocalEndpoint(base);
    }),
  );
  const needsModelSetup = $derived(data.providers.loaded && !hasUsableProvider);
  const showSetupGuide = $derived(needsModelSetup && !assistant.messages.length);
  const ideas = $derived(
    ui.profileQuery !== null && ui.activeProfile
      ? [
          ui.activeProfile.is_self ? '看看我最近的发帖记录' : '看看 TA 最近的发言记录',
          '查看常逛的贴吧分布',
          '有没有需要注意的异常记录',
        ]
      : workspace.active.kind === 'thread'
        ? ['总结本帖脉络', '看图检查是否违规', '查楼主成分']
        : workspace.active.kind === 'forum'
          ? ['排查本吧违规帖', '看看最近热议什么', '检查吧规漏洞']
          : ['检查待审与近期日志', '搜全吧讨论', '查看即将到期的循环封禁'],
  );

  const lastAssistantId = $derived.by(() => {
    for (let i = assistant.messages.length - 1; i >= 0; i -= 1) {
      if (assistant.messages[i].role === 'assistant') return assistant.messages[i].id;
    }
    return null;
  });

  const canSend = $derived(
    !assistant.sending && !processingImages && (input.trim().length > 0 || pendingImages.length > 0),
  );

  const voiceConfig = $derived(data.assistant.value as AssistantConfigWithVoice | null);
  const enabledProviders = $derived(data.providers.value.filter((p) => p.enabled));
  const enabledProtocols = $derived(enabledProviders.map((p) => p.protocol));
  const activeProviderProtocol = $derived.by(() => {
    const routedId = voiceConfig?.routing?.assistant_provider_id;
    if (routedId) {
      const match = enabledProviders.find((p) => p.id === routedId);
      if (match) return match.protocol;
    }
    return enabledProviders[0]?.protocol ?? null;
  });
  const voiceMode = $derived<VoiceInputMode>(voiceConfig?.voice_input_mode ?? 'auto');
  const voiceAutoSend = $derived(Boolean(voiceConfig?.voice_auto_send));
  const sttProviderId = $derived(voiceConfig?.stt_provider_id ?? null);
  const sttModel = $derived(voiceConfig?.stt_model ?? null);

  const streamingMsg = $derived(
    assistant.streamingId ? assistant.messages.find((m) => m.id === assistant.streamingId) : undefined,
  );
  const thinkingDisplay = $derived(
    data.assistant.value && assistantRp.activePreset
      ? resolveThinkingDisplay(data.assistant.value.thinking_display_policy, assistantRp.activePreset)
      : 'hidden',
  );
  const streamedReply = $derived(streamingMsg && parseAssistantThinking(streamingMsg.content, streamingMsg.thinking, true));
  const streamTick = $derived(
    (streamedReply?.content.length ?? 0) +
      (thinkingDisplay === 'expanded' ? (streamedReply?.thinking.length ?? 0) : 0) +
      (streamingMsg?.tool_steps?.length ?? 0) +
      (assistant.activeTool?.length ?? 0) +
      (assistant.revealing?.length ?? 0),
  );

  $effect(() => {
    return () => {
      if (copyTimer) clearTimeout(copyTimer);
    };
  });

  $effect(() => {
    void assistant.restore();
    data.assistant.ensure();
    data.providers.ensure();
    if (!ui.mobile) box?.focus();
  });

  $effect(() => {
    if (!ui.assistantDraft) return;
    untrack(() => {
      const [text, material] = [ui.assistantDraft, ui.assistantMaterial];
      ui.assistantDraft = '';
      ui.assistantMaterial = null;
      view = 'chat';
      const mat =
        material && typeof material === 'object' && !Array.isArray(material)
          ? (material as Record<string, JsonValue>)
          : null;
      void submit(text, mat);
    });
  });

  $effect(() => {
    void [assistant.messages.length, assistant.sending, streamTick, assistant.error, view];
    if (view !== 'chat' || !stick) return;
    void tick().then(() => scroller && (scroller.scrollTop = scroller.scrollHeight));
  });

  function pinToBottom() {
    if (scroller) scroller.scrollTop = scroller.scrollHeight;
  }

  function handleScrollerResize() {
    const el = scroller;
    if (!el) return;
    const prevHeight = lastScrollerHeight;
    const nextHeight = el.clientHeight;
    lastScrollerHeight = nextHeight;
    const delta = prevHeight - nextHeight;
    if (delta <= 0) return;

    if (stick || Date.now() < focusPinUntil || el.scrollHeight - el.scrollTop - prevHeight < 80) {
      suppressUnstickUntil = Date.now() + 260;
      stick = true;
      pinToBottom();
      requestAnimationFrame(pinToBottom);
    } else {
      // 正在翻看历史：随视口收缩同步上移，保持原先可见的消息不被遮挡
      suppressUnstickUntil = Date.now() + 200;
      el.scrollTop = Math.min(Math.max(0, el.scrollHeight - nextHeight), el.scrollTop + delta);
    }
  }

  function scheduleScrollerResize() {
    cancelAnimationFrame(resizeFrame);
    resizeFrame = requestAnimationFrame(handleScrollerResize);
  }

  function clearFocusPin() {
    cancelAnimationFrame(focusPinFrame);
    focusPinTimers.forEach(clearTimeout);
    focusPinTimers = [];
    focusPinUntil = 0;
  }

  // 部分 Android 机型（MIUI / HyperOS）键盘是平滑弹出的，需要分几次贴底
  function handleComposerFocus() {
    untrack(() => {
      clearFocusPin();
      const el = scroller;
      if (!el || (!stick && el.scrollHeight - el.scrollTop - el.clientHeight >= 80)) return;
      stick = true;
      focusPinUntil = Date.now() + 650;
      const pin = () => {
        if (stick) pinToBottom();
      };
      focusPinFrame = requestAnimationFrame(pin);
      focusPinTimers = [140, 320].map((delay) => setTimeout(pin, delay));
    });
  }

  $effect(() => {
    const el = scroller;
    if (!el) return;
    lastScrollerHeight = el.clientHeight;
    const observer = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(handleScrollerResize);
    observer?.observe(el);
    const vv = window.visualViewport;
    vv?.addEventListener('resize', scheduleScrollerResize);
    return () => {
      observer?.disconnect();
      vv?.removeEventListener('resize', scheduleScrollerResize);
      cancelAnimationFrame(resizeFrame);
      clearFocusPin();
    };
  });

  $effect(() => {
    void ui.imeInset;
    untrack(scheduleScrollerResize);
  });

  function toggleView(target: 'history' | 'memory' | 'rp') {
    if (view === target) {
      view = 'chat';
      return;
    }
    view = target;
    if (target === 'history') void assistant.loadSessions();
    else if (target === 'memory') void assistant.loadMemoryPanel();
    else rpTarget = null;
  }

  function startNewChat() {
    assistant.startOver();
    pendingImages = [];
    view = 'chat';
    if (!ui.mobile) void tick().then(() => box?.focus());
  }

  async function appendFiles(files: File[]) {
    if (!files.length) return;
    if (pendingImages.length >= MAX_IMAGE_ATTACHMENTS) {
      ui.toast(`单次最多添加 ${MAX_IMAGE_ATTACHMENTS} 张图片`, 'info');
      return;
    }
    processingImages = true;
    try {
      const { items, errors } = await processImageFiles(files, pendingImages.length);
      if (items.length > 0) {
        pendingImages = [...pendingImages, ...items].slice(0, MAX_IMAGE_ATTACHMENTS);
      }
      if (errors.length > 0) {
        ui.toast(errors[0], 'info');
      }
    } finally {
      processingImages = false;
    }
  }

  function handlePaste(event: ClipboardEvent) {
    const files = extractClipboardImages(event.clipboardData);
    if (files.length > 0) {
      event.preventDefault();
      void appendFiles(files);
    }
  }

  function handleFilePick(event: Event) {
    const el = event.currentTarget as HTMLInputElement;
    const files = Array.from(el.files ?? []);
    el.value = '';
    if (files.length > 0) void appendFiles(files);
  }

  async function submit(text?: string, material?: Record<string, JsonValue> | null) {
    if (needsModelSetup) {
      workspace.openSettings('models');
      return;
    }
    const content = (text ?? input).trim();
    const attached = text === undefined ? pendingImages : [];
    if ((!content && attached.length === 0) || assistant.sending || processingImages) return;
    if (text === undefined) {
      input = '';
      pendingImages = [];
    }
    stick = true;
    await assistant.send(content, material, toImagePayloads(attached));
    if (!ui.mobile) box?.focus();
  }

  async function copyReply(messageId: string, content: string) {
    if (!content.trim()) return;
    const ok = await copyText(content);
    if (!ok) {
      ui.toast('复制失败，请手动选中复制', 'danger');
      return;
    }
    ui.toast('已复制回复', 'success');
    copiedMessageId = messageId;
    if (copyTimer) clearTimeout(copyTimer);
    copyTimer = setTimeout(() => {
      copiedMessageId = null;
      copyTimer = null;
    }, 1800);
  }

  function openSettingsFromAssistant(tab: 'models' | 'assistant') {
    workspace.openSettings(tab);
    if (!ui.dockDrawer) {
      ui.assistantOpen = false;
    }
  }

  async function regenerateLastReply() {
    if (assistant.sending) return;
    if (needsModelSetup) {
      openSettingsFromAssistant('models');
      return;
    }
    stick = true;
    await assistant.regenerateLast();
  }

  // 外部（如设置页）指定了默认子视图时立即切换
  $effect(() => {
    const initial = ui.assistantInitialView;
    if (initial) {
      view = initial;
      rpTarget = initial === 'rp' ? ui.assistantRpTarget : null;
      ui.assistantRpTarget = null;
      ui.assistantInitialView = null;
    }
  });

  $effect(() => {
    void assistantRp.ensureOverview().catch(() => undefined);
  });

  $effect(() => {
    const sid = assistant.sessionId;
    if (sid !== assistantRp.currentSessionId) {
      void assistantRp.loadSessionState(sid);
    }
  });

  let quickImportInput = $state<HTMLInputElement>();
  let importingCharacter = $state(false);

  async function handleQuickCharacterImport(e: Event) {
    const el = e.currentTarget as HTMLInputElement;
    const file = el.files?.[0];
    el.value = '';
    if (!file || importingCharacter) return;
    importingCharacter = true;
    try {
      const res = await api.rp.importCharacterCard(file);
      await assistantRp.ensure(true);
      await assistantRp.switchCharacter(res.card.id);
      const extras: string[] = [];
      if (res.imported_lore_count > 0) extras.push(`世界书 ${res.imported_lore_count} 条`);
      if (res.imported_cleaner_count > 0) extras.push(`正则 ${res.imported_cleaner_count} 条`);
      ui.toast(
        extras.length
          ? `已导入并切换到「${res.card.name}」（含${extras.join('、')}）`
          : `已导入并切换到「${res.card.name}」`,
        'success',
      );
    } catch (err) {
      ui.toast(errorText(err), 'danger');
    } finally {
      importingCharacter = false;
    }
  }

  const characterOptions = $derived(assistantRp.characters.map((card) =>
    characterOption(card, card.id === assistantRp.globalCharacterId ? '默认' : undefined),
  ));

  const rpHeaderLabel = $derived.by(() => {
    const c = assistantRp.activeCharacter?.name;
    const p = assistantRp.activePreset?.name;
    if (c && p) return `${c} · ${p}`;
    return c || p || '';
  });

  function openLink(link: DeepLinkCard) {
    openDeepLink(link.kind, link.target);
    if (ui.mobile && (link.kind === 'forum' || link.kind === 'thread')) {
      ui.assistantOpen = false;
    }
  }
</script>

<div class="flex h-full flex-col">
  <input
    bind:this={quickImportInput}
    type="file"
    accept="*/*"
    class="sr-only"
    onchange={handleQuickCharacterImport}
  />
  <AssistantHeader
    {view}
    readOnly={Boolean(data.assistant.value?.permissions?.read_only_lock)}
    rpLabel={rpHeaderLabel}
    toolsEnabled={assistantRp.toolsEnabled}
    {characterOptions}
    characterId={assistantRp.activeCharacter?.id ?? ''}
    characterSwitchDisabled={assistant.sending || assistantRp.sessionBusy || importingCharacter}
    {importingCharacter}
    onSelectCharacter={(id) => void assistantRp.switchCharacter(id)}
    onImportCharacter={() => quickImportInput?.click()}
    onToggleHistory={() => toggleView('history')}
    onToggleMemory={() => toggleView('memory')}
    onToggleRp={() => toggleView('rp')}
    onNewChat={startNewChat}
    onOpenSettings={() => openSettingsFromAssistant('assistant')}
    onClose={() => (ui.assistantOpen = false)}
  />

  {#if view === 'history'}
    <AssistantHistoryPanel
      onSelectSession={async (sessionId) => {
        await assistant.switchSession(sessionId);
        await assistantRp.loadSessionState(sessionId);
        view = 'chat';
      }}
      onNewChat={startNewChat}
    />
  {:else if view === 'memory'}
    <AssistantMemoryPanel />
  {:else if view === 'rp'}
    {#key rpTarget}
    <AssistantRpPanel
      initialTab={rpTarget?.tab}
      initialCharacterId={rpTarget?.characterId}
      initialPackId={rpTarget?.packId}
      onClose={() => (view = 'chat')}
      onAppliedGreeting={() => {
        view = 'chat';
        stick = true;
      }}
    />
    {/key}
  {:else}
    <div
      bind:this={scroller}
      class="scroll-y min-h-0 flex-1 px-4 py-4"
      aria-live="polite"
      aria-busy={assistant.sending}
      onscroll={() => {
        if (!scroller) return;
        const atBottom = scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight < 64;
        if (atBottom || Date.now() >= suppressUnstickUntil) stick = atBottom;
      }}
    >
      {#if !assistant.messages.length}
        <AssistantEmptyState
          {showSetupGuide}
          {ideas}
          onPickIdea={(idea) => void submit(idea)}
          onGotoModels={() => openSettingsFromAssistant('models')}
        />
      {/if}

      <AssistantMessageList
        {lastAssistantId}
        {copiedMessageId}
        {thinkingDisplay}
        cleaners={assistantRp.activeCleaners}
        onCopyReply={(id, content) => void copyReply(id, content)}
        onRegenerate={() => void regenerateLastReply()}
        onRegenerateMessage={(id) => void assistant.regenerateMessage(id)}
        onEditMessage={(id, content) => assistant.editMessage(id, content)}
        onDeleteMessage={(id, truncateAfter) => assistant.deleteMessage(id, truncateAfter)}
        onSwipeMessage={(id, index) => void assistant.swipeMessage(id, index)}
        onOpenLink={openLink}
        onRetryLast={() => assistant.retry()}
      />
    </div>

    <AssistantComposer
      bind:input
      bind:box
      bind:fileInputEl
      {contextCapsule}
      {pendingImages}
      {processingImages}
      {needsModelSetup}
      {canSend}
      {voiceMode}
      {voiceAutoSend}
      {sttProviderId}
      {sttModel}
      {activeProviderProtocol}
      {enabledProtocols}
      onSubmit={() => void submit()}
      onPaste={handlePaste}
      onFilePick={handleFilePick}
      onRemoveImage={(idx) => (pendingImages = pendingImages.filter((_, i) => i !== idx))}
      onStop={() => assistant.stop()}
      onFocusInput={handleComposerFocus}
      onVoiceError={(msg) => ui.toast(msg, 'danger')}
    />
  {/if}
</div>
