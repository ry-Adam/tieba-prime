<script lang="ts">
  import CircleAlert from 'lucide-svelte/icons/circle-alert';
  import CircleCheck from 'lucide-svelte/icons/circle-check';
  import Info from 'lucide-svelte/icons/info';
  import X from 'lucide-svelte/icons/x';
  import { ui } from '$lib/stores/ui.svelte';
  import { hidePopoverSafe, showPopoverSafe, supportsPopover } from '$lib/utils/popover';

  const popoverOk = supportsPopover();
  let host: HTMLElement | undefined = $state();

  // 每次有新提示都重新进入最上层，保证不会被后开的弹窗盖住；
  // Chromium < 114（如 Android 14 自带 WebView 113）不支持 Popover API 时降级为 fixed z-[9999]。
  $effect(() => {
    const visible = ui.toasts.length > 0;
    if (!host || !popoverOk) return;
    hidePopoverSafe(host);
    if (visible) showPopoverSafe(host);
  });
</script>

<div
  bind:this={host}
  popover={popoverOk ? 'manual' : undefined}
  role="status"
  aria-live="polite"
  class="pointer-events-none fixed top-auto left-auto z-[9999] m-0 w-auto max-w-[min(420px,calc(100vw-2rem))] flex-col items-end gap-2 border-0 bg-transparent p-0 text-ink {popoverOk
    ? 'open:flex'
    : ui.toasts.length > 0
      ? 'flex'
      : 'hidden'} max-md:inset-x-0 max-md:top-auto max-md:mx-auto max-md:w-[calc(100vw-2rem)] max-md:max-w-sm max-md:translate-x-0 max-md:items-stretch {ui.shortViewport
    ? 'right-[max(0.75rem,env(safe-area-inset-right,0px))] bottom-[calc(0.5rem+env(safe-area-inset-bottom,0px)+var(--ime-inset,var(--vv-bottom,0px)))]'
    : ui.profileQuery !== null
      ? 'right-4 bottom-[calc(1rem+var(--ime-inset,var(--vv-bottom,0px)))] max-md:bottom-[calc(var(--ime-inset,var(--vv-bottom,0px))+max(20px,env(safe-area-inset-bottom,0px)))]'
      : 'right-4 bottom-[calc(1rem+var(--ime-inset,var(--vv-bottom,0px)))] max-md:bottom-[calc(4.5rem+env(safe-area-inset-bottom,0px)+var(--ime-inset,var(--vv-bottom,0px)))]'}"
>
  {#each ui.toasts as toast (toast.id)}
    <div
      class="pointer-events-none flex w-fit min-w-[200px] max-w-full animate-[rise_.18s_ease-out] items-start gap-2 rounded-[14px] border border-line bg-raised px-3.5 py-2 text-left text-[13px] shadow-pop max-md:w-full max-md:min-w-0 md:text-sm {ui.shortViewport
        ? 'py-1.5 text-xs'
        : ''}"
      data-testid="toast-item"
    >
      {#if toast.tone === 'success'}<CircleCheck size={15} class="mt-[2px] shrink-0 text-ok-text" />
      {:else if toast.tone === 'danger'}<CircleAlert size={15} class="mt-[2px] shrink-0 text-danger-text" />
      {:else}<Info size={15} class="mt-[2px] shrink-0 text-ink-3" />{/if}
      <span class="min-w-0 flex-1 break-words text-left leading-snug">{toast.text}</span>
      <div class="pointer-events-auto ml-auto -my-1 -mr-1.5 flex shrink-0 items-center gap-0.5">
        {#if toast.action}
          {const action = $derived(toast.action)}
          <button
            class="btn btn-quiet pointer-events-auto h-7 shrink-0 px-2 text-accent-text pointer-coarse:min-h-9"
            onclick={() => {
              ui.dropToast(toast.id);
              action.run();
            }}>{action.label}</button
          >
        {/if}
        <button
          class="btn btn-quiet pointer-events-auto h-7 w-7 shrink-0 px-0 pointer-coarse:min-h-9 pointer-coarse:min-w-9"
          aria-label="关闭提示"
          onclick={() => ui.dropToast(toast.id)}
          ><X size={14} /></button
        >
      </div>
    </div>
  {/each}
</div>
