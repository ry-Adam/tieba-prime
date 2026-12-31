<script lang="ts">
  import Link2 from 'lucide-svelte/icons/link-2';
  import X from 'lucide-svelte/icons/x';
  import { openTiebaLink } from '$lib/stores/deeplink.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import { describeParsedTiebaTarget, parseTiebaLink, type ParsedTiebaTarget } from '$lib/utils/tieba-link';

  const LAST_SEEN_KEY = 'ui.clipboardLinkLastSeen';
  const AUTO_DISMISS_MS = 6_000;

  let visible = $state(false);
  let detectedRaw = $state('');
  let detectedTarget = $state<ParsedTiebaTarget | null>(null);
  let lastSeen = $state<string>(readLastSeen());
  let hideTimer: ReturnType<typeof setTimeout> | null = null;
  let checking = false;

  const detectedDesc = $derived(detectedTarget ? describeParsedTiebaTarget(detectedTarget) : null);

  function readLastSeen(): string {
    try {
      return localStorage.getItem(LAST_SEEN_KEY) ?? '';
    } catch {
      return '';
    }
  }

  function rememberClipboard(raw: string): void {
    lastSeen = raw;
    try {
      localStorage.setItem(LAST_SEEN_KEY, raw);
    } catch {
      // 隐私模式静默忽略
    }
  }

  function clearTimer(): void {
    if (hideTimer !== null) {
      clearTimeout(hideTimer);
      hideTimer = null;
    }
  }

  function dismiss(): void {
    clearTimer();
    if (detectedRaw) rememberClipboard(detectedRaw);
    visible = false;
  }

  function openDetected(): void {
    const raw = detectedRaw;
    dismiss();
    if (raw) {
      void openTiebaLink(raw, { source: 'clipboard' });
    }
  }

  async function sniffClipboard(): Promise<void> {
    if (!ui.clipboardLinkSniff || checking) return;
    if (typeof document === 'undefined' || document.visibilityState !== 'visible') return;
    if (typeof navigator === 'undefined' || typeof navigator.clipboard?.readText !== 'function') return;
    checking = true;
    try {
      const text = await navigator.clipboard.readText();
      const trimmed = typeof text === 'string' ? text.trim() : '';
      if (!trimmed || trimmed === lastSeen) return;
      const target = parseTiebaLink(trimmed);
      if (!target) return;
      rememberClipboard(trimmed);
      detectedRaw = trimmed;
      detectedTarget = target;
      visible = true;
      clearTimer();
      hideTimer = setTimeout(() => {
        visible = false;
        hideTimer = null;
      }, AUTO_DISMISS_MS);
    } catch {
      // 无权限、未聚焦或系统拦截时静默跳过，绝不弹窗打扰
    } finally {
      checking = false;
    }
  }

  $effect(() => {
    if (typeof document === 'undefined') return;
    const onVisibilityChange = () => {
      if (document.visibilityState === 'visible') {
        void sniffClipboard();
      }
    };
    document.addEventListener('visibilitychange', onVisibilityChange);
    return () => {
      document.removeEventListener('visibilitychange', onVisibilityChange);
      clearTimer();
    };
  });
</script>

{#if visible && detectedTarget && detectedDesc}
  <div
    class="pointer-events-none fixed inset-x-0 bottom-[calc(env(safe-area-inset-bottom)+var(--ime-inset,0px)+4.5rem)] z-[90] flex justify-center px-4 md:bottom-6"
    role="status"
    aria-live="polite"
    data-testid="clipboard-link-pill"
  >
    <div
      class="pointer-events-auto flex max-w-[min(420px,100%)] items-center gap-2 rounded-full border border-line-strong bg-panel/95 py-1.5 pr-1.5 pl-3 text-xs text-ink shadow-lg backdrop-blur-md"
    >
      <Link2 size={14} class="shrink-0 text-accent-text" />
      <div class="min-w-0 flex-1 truncate">
        <span class="font-medium">检测到贴吧链接</span>
        <span class="text-ink-3"> · {detectedDesc.summary}</span>
      </div>
      <button
        type="button"
        class="btn btn-primary h-7 shrink-0 rounded-full px-3 text-xs font-medium whitespace-nowrap"
        onclick={openDetected}
      >
        打开
      </button>
      <button
        type="button"
        class="btn btn-quiet h-7 w-7 shrink-0 rounded-full px-0 text-ink-3 hover:text-ink"
        aria-label="关闭"
        onclick={dismiss}
      >
        <X size={13} />
      </button>
    </div>
  </div>
{/if}
