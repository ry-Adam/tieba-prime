<script lang="ts">
  import ShieldCheck from 'lucide-svelte/icons/shield-check';
  import { lockScrollBleed } from '$lib/utils/keyboard';
  import X from 'lucide-svelte/icons/x';
  import { ui } from '$lib/stores/ui.svelte';

  const STORAGE_KEY = 'tieba_prime_disclaimer_v1';

  let { readonly = false, onclose }: { readonly?: boolean; onclose: () => void } = $props();

  const id = $props.id();
  let dialog: HTMLDialogElement;

  const ITEMS = [
    '贴吧 Prime 是一款第三方开源贴吧客户端与学习交流工具，仅供技术学习与个人体验，请于下载后 24 小时内删除。',
    '隐私与本地存储：你的登录凭据、账号信息与偏好设置仅保存在本机设备中，不会上传至任何第三方服务器。',
    '独立声明：本软件与百度公司及百度贴吧官方无任何隶属、授权或合作关系；使用本软件产生的网络交互均直接连接贴吧官方接口。',
    '合规使用：请理性发言、合理控制批量操作频率，自觉遵守贴吧社区规范及相关法律法规。',
  ];

  function accept() {
    try {
      localStorage.setItem(STORAGE_KEY, 'accepted');
    } catch {
      // 忽略本地存储不可用，仅在当前会话关闭
    }
    onclose();
  }

  function closeReadonly() {
    if (readonly) onclose();
  }

  $effect(() => {
    dialog.showModal();
    const release = ui.pushLayer(id, () => {
      if (readonly) onclose();
    });
    return () => {
      release();
      dialog.close();
    };
  });
</script>

<dialog
  bind:this={dialog}
  aria-labelledby="{id}-title"
  data-testid="first-run-disclaimer-modal"
  class="m-auto max-h-[min(86dvh,720px)] w-[calc(100vw-32px)] max-w-[460px] flex-col overflow-hidden rounded-2xl border border-line bg-panel p-0 text-ink shadow-pop outline-none open:flex dark:ring-1 dark:ring-white/[0.06]"
  oncancel={(e) => {
    e.preventDefault();
    if (readonly) onclose();
  }}
  {@attach lockScrollBleed}
  onpointerdown={(e) => {
    if (readonly && e.target === dialog) onclose();
  }}
>
  <header class="flex shrink-0 items-center justify-between gap-3 border-b border-line py-3.5 pr-3 pl-5">
    <div class="flex min-w-0 items-center gap-2">
      <span class="flex size-7 shrink-0 items-center justify-center rounded-lg bg-accent-soft text-accent-text">
        <ShieldCheck size={16} />
      </span>
      <h2 id="{id}-title" class="min-w-0 truncate text-[16px] font-semibold text-ink">
        使用须知与免责声明
      </h2>
    </div>
    {#if readonly}
      <button
        type="button"
        class="btn btn-quiet btn-icon"
        aria-label="关闭"
        onclick={closeReadonly}
      >
        <X size={17} />
      </button>
    {/if}
  </header>

  <div class="scroll-y min-h-0 flex-1 space-y-3 px-5 py-4">
    {#each ITEMS as text, idx (idx)}
      <p class="rounded-xl border border-line/70 bg-bg/50 px-3.5 py-2.5 text-[13px] leading-relaxed text-ink-2">
        {text}
      </p>
    {/each}
  </div>

  <footer class="flex shrink-0 items-center justify-end gap-2 border-t border-line px-5 py-3.5 pb-[max(14px,env(safe-area-inset-bottom))]">
    {#if readonly}
      <button
        type="button"
        class="btn btn-primary h-9 px-5 text-sm"
        data-testid="disclaimer-readonly-close"
        onclick={closeReadonly}
      >
        我知道了
      </button>
    {:else}
      <button
        type="button"
        class="btn btn-primary h-9 w-full justify-center text-sm"
        data-testid="first-run-disclaimer-accept"
        onclick={accept}
      >
        已知悉并同意继续
      </button>
    {/if}
  </footer>
</dialog>
