<script lang="ts">
  import type { Snippet } from 'svelte';
  import X from 'lucide-svelte/icons/x';
  import { lockScrollBleed } from '$lib/utils/keyboard';
  import { ui } from '$lib/stores/ui.svelte';

  interface Props {
    title: string;
    onclose: () => void;
    children: Snippet;
    footer?: Snippet;
    width?: number;
    /** 正在提交时不允许关闭 */
    locked?: boolean;
  }
  let { title, onclose, children, footer, width = 480, locked = false }: Props = $props();

  const id = $props.id();
  let dialog: HTMLDialogElement;

  const close = () => {
    if (!locked) onclose();
  };

  const FOCUSABLE =
    'a[href], button:not(:disabled), input:not(:disabled):not([type="hidden"]), select:not(:disabled), textarea:not(:disabled), [tabindex]:not([tabindex="-1"])';

  function trapTab(e: KeyboardEvent) {
    if (e.key !== 'Tab' || !dialog) return;
    const nodes = [...dialog.querySelectorAll<HTMLElement>(FOCUSABLE)].filter(
      (el) => el.offsetParent !== null || el === document.activeElement,
    );
    if (!nodes.length) {
      e.preventDefault();
      dialog.focus();
      return;
    }
    const first = nodes[0];
    const last = nodes[nodes.length - 1];
    if (e.shiftKey) {
      if (document.activeElement === first || !dialog.contains(document.activeElement)) {
        e.preventDefault();
        last.focus();
      }
    } else if (document.activeElement === last || !dialog.contains(document.activeElement)) {
      e.preventDefault();
      first.focus();
    }
  }

  let bodyEl: HTMLDivElement | undefined = $state();

  function scrollFocusedControlIntoView(target: EventTarget | null) {
    if (!(target instanceof HTMLElement) || !bodyEl?.contains(target)) return;
    if (!target.matches('input, textarea, select, [contenteditable="true"]')) return;
    requestAnimationFrame(() => {
      target.scrollIntoView({ block: 'center', behavior: 'instant' });
    });
  }

  $effect(() => {
    const prevFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    dialog.showModal();
    const release = ui.pushLayer(id, close);
    const vv = typeof window !== 'undefined' ? window.visualViewport : null;
    const onResize = () => scrollFocusedControlIntoView(document.activeElement);
    window.addEventListener('resize', onResize);
    vv?.addEventListener('resize', onResize);
    return () => {
      window.removeEventListener('resize', onResize);
      vv?.removeEventListener('resize', onResize);
      release();
      dialog.close();
      if (prevFocus && prevFocus.isConnected) {
        requestAnimationFrame(() => prevFocus.focus());
      }
    };
  });
</script>

<dialog
  bind:this={dialog}
  aria-labelledby="{id}-title"
  class="vv-dialog-modal m-auto max-h-[min(86dvh,860px)] w-[calc(100vw-32px)] flex-col overflow-hidden rounded-2xl border border-line bg-panel p-0 shadow-pop outline-none open:flex dark:ring-1 dark:ring-white/[0.06] max-md:mt-auto max-md:mb-0 max-md:max-h-[92dvh] max-md:w-full max-md:max-w-none! max-md:animate-[sheet-in_.22s_cubic-bezier(.2,.8,.2,1)]! max-md:rounded-b-none max-md:border-x-0 max-md:border-b-0"
  style:max-width="{width}px"
  style:max-height={ui.shortViewport ? 'calc(var(--vvh, 100dvh) - 8px)' : undefined}
  onkeydown={trapTab}
  oncancel={(e) => {
    e.preventDefault();
    close();
  }}
  {@attach lockScrollBleed}
  onpointerdown={(e) => {
    if (e.target === dialog) close();
  }}
>
  <header
    class="flex shrink-0 items-center justify-between gap-3 border-b border-line/70 {ui.shortViewport
      ? 'py-2 pr-2.5 pl-4'
      : 'py-3.5 pr-3 pl-5'}"
  >
    <h2 id="{id}-title" class="min-w-0 truncate {ui.shortViewport ? 'text-base' : 'text-lg'} font-semibold">{title}</h2>
    <button class="btn btn-quiet btn-icon {ui.shortViewport ? 'size-9' : ''}" onclick={close} disabled={locked} aria-label="关闭"><X size={17} /></button>
  </header>
  <div
    bind:this={bodyEl}
    class="scroll-y overscroll-contain min-h-0 flex-1 {ui.shortViewport ? 'px-4 pt-2.5' : 'px-5 pt-4'} {!footer
      ? ui.shortViewport
        ? 'pb-[max(12px,env(safe-area-inset-bottom,0px))]'
        : 'pb-[max(20px,env(safe-area-inset-bottom,0px))]'
      : ui.shortViewport
        ? 'pb-3'
        : 'pb-5'}"
    onfocusin={(e) => scrollFocusedControlIntoView(e.target)}
  >
    {@render children()}
  </div>
  {#if footer}
    <footer
      class="flex shrink-0 flex-wrap items-center justify-end gap-2 border-t border-line {ui.shortViewport
        ? 'px-4 py-2 pb-[max(8px,env(safe-area-inset-bottom))]'
        : 'px-5 py-3 pb-[max(12px,env(safe-area-inset-bottom))]'}"
    >
      {@render footer()}
    </footer>
  {/if}
</dialog>
