<script lang="ts">
  import Copy from 'lucide-svelte/icons/copy';
  import ExternalLink from 'lucide-svelte/icons/external-link';
  import { copyText } from '$lib/actions';
  import { desktop } from '$lib/desktop-bridge';
  import { ui, type ExternalUrlRequest } from '$lib/stores/ui.svelte';
  import Modal from '../ui/Modal.svelte';

  let { request, onclose }: { request: ExternalUrlRequest; onclose: () => void } = $props();
  let busy = $state(false);

  async function confirmOpen() {
    if (busy) return;
    busy = true;
    try {
      const res = await desktop.confirmExternalUrl(request.token);
      if (!res.ok) {
        ui.toast(res.error || '未能打开外部链接，请重试', 'danger');
        return;
      }
      onclose();
    } catch (error) {
      ui.toast(error instanceof Error ? error.message : '未能打开外部链接，请重试', 'danger');
    } finally {
      busy = false;
    }
  }
</script>

<Modal title="即将打开外部网页" width={440} locked={busy} {onclose}>
  <div class="flex flex-col gap-3 text-sm leading-relaxed text-ink-2">
    <p>
      即将使用系统浏览器打开外部站点
      <strong class="font-semibold text-ink">{request.host}</strong>。请确认域名可信后再继续。
    </p>
    <div class="rounded-lg border border-line bg-sunken px-3 py-2.5">
      <div class="mb-1 text-xs font-medium text-ink-3">目标地址</div>
      <p class="break-all font-mono text-xs leading-relaxed text-ink">{request.url}</p>
    </div>
  </div>
  {#snippet footer()}
    <button
      type="button"
      class="btn mr-auto"
      onclick={() => void copyText(request.url, '链接')}
    >
      <Copy size={14} />复制链接
    </button>
    <button type="button" class="btn" disabled={busy} onclick={onclose}>取消</button>
    <button type="button" class="btn btn-primary" disabled={busy} onclick={confirmOpen}>
      <ExternalLink size={14} />{busy ? '正在打开…' : '继续打开'}
    </button>
  {/snippet}
</Modal>
