<script lang="ts">
  import AlertTriangle from 'lucide-svelte/icons/alert-triangle';
  import Download from 'lucide-svelte/icons/download';
  import Images from 'lucide-svelte/icons/images';
  import RefreshCw from 'lucide-svelte/icons/refresh-cw';
  import { saveBlob } from '$lib/actions';
  import { api, errorText } from '$lib/api';
  import Modal from '$lib/components/ui/Modal.svelte';
  import Segmented from '$lib/components/ui/Segmented.svelte';
  import Switch from '$lib/components/ui/Switch.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import type { ThreadExportFormat, ThreadExportResult } from '$lib/types';

  let { tid, title, onclose }: { tid: number; title: string; onclose: () => void } = $props();

  let format = $state<ThreadExportFormat>('markdown');
  let includeComments = $state(true);
  let lzOnly = $state(false);
  let inlineImages = $state(false);
  let busy = $state(false);
  let lastResult = $state<ThreadExportResult | null>(null);
  let syncing = $state(false);
  let zipping = $state(false);
  let syncNote = $state<{ text: string; warnings: string[] } | null>(null);

  async function syncNewFloors() {
    if (syncing || busy || zipping) return;
    syncing = true;
    syncNote = null;
    try {
      const res = await api.syncArchivedThread(tid, {
        max_pages: 5,
        include_comments: includeComments,
      });
      const text =
        res.added_posts > 0
          ? `增量同步完成：新增 ${res.added_posts} 楼（已存至 ${res.last_synced_floor} 楼）`
          : `本地存档已是最新（已存至 ${res.last_synced_floor} 楼）`;
      syncNote = { text, warnings: res.warnings };
      ui.toast(res.added_posts > 0 ? `新增 ${res.added_posts} 楼` : '本地存档已是最新', res.added_posts > 0 ? 'success' : 'info');
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      syncing = false;
    }
  }

  async function runExportImagesZip() {
    if (zipping || busy || syncing) return;
    zipping = true;
    try {
      const res = await api.exportThreadImages(tid, {
        max_pages: null,
        lz_only: lzOnly,
      });
      const parts = [res.imageCount > 0 ? `${res.imageCount} 张原图` : res.filename];
      if (res.skippedCount > 0) parts.push(`跳过 ${res.skippedCount} 张`);
      const where = res.location ? `，已存至${res.location}` : '';
      ui.toast(`已打包下载图片（${parts.join('，')}）${where}`, 'success');
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      zipping = false;
    }
  }

  const sizeLabel = (bytes: number) =>
    bytes < 1024 ? `${bytes} B` : bytes < 1024 * 1024 ? `${(bytes / 1024).toFixed(1)} KB` : `${(bytes / 1024 / 1024).toFixed(2)} MB`;

  async function runExport() {
    if (busy) return;
    busy = true;
    try {
      const res = await api.exportThread(tid, {
        format,
        include_comments: includeComments,
        lz_only: lzOnly,
        inline_images: inlineImages,
        max_pages: null,
      });
      lastResult = res;
      const mime = res.content_type || 'text/plain;charset=utf-8';
      const blob = new Blob([res.content], { type: mime });
      const filename = res.filename || `thread-${tid}.${format === 'markdown' ? 'md' : format}`;
      const location = await saveBlob(filename, blob, mime);
      ui.toast(
        location
          ? `已导出存档到${location}（${res.posts_count} 条内容，${sizeLabel(blob.size)}）`
          : `已导出存档（${res.posts_count} 条内容，${sizeLabel(blob.size)}）`,
        'success',
      );
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      busy = false;
    }
  }
</script>

<Modal title="导出帖子存档" width={480} {onclose}>
  <div class="flex flex-col gap-4">
    <div class="flex items-start justify-between gap-3">
      <p class="line-clamp-2 min-w-0 flex-1 text-sm text-ink-2">{title}</p>
      <button
        type="button"
        class="btn min-h-8 shrink-0 gap-1 px-2.5 text-xs pointer-coarse:min-h-10"
        disabled={syncing || busy || zipping}
        onclick={() => void syncNewFloors()}
      >
        <RefreshCw size={13} class={syncing ? 'animate-spin' : ''} />
        {syncing ? '同步中…' : '增量同步新楼层'}
      </button>
    </div>

    {#if syncNote}
      <div class="rounded-lg border border-line bg-sunken/60 px-3 py-2 text-xs text-ink-2">
        <p>{syncNote.text}</p>
        {#if syncNote.warnings.length}
          <div class="mt-1.5 flex flex-col gap-1 text-warn-text">
            {#each syncNote.warnings as w, i (i)}
              <span class="flex items-start gap-1"><AlertTriangle size={12} class="mt-0.5 shrink-0" />{w}</span>
            {/each}
          </div>
        {/if}
      </div>
    {/if}

    <div>
      <p class="mb-1.5 text-xs font-medium text-ink-3">导出格式</p>
      <Segmented
        bind:value={format}
        label="导出格式"
        options={[
          { value: 'markdown', label: 'Markdown' },
          { value: 'html', label: '安全单文件网页' },
          { value: 'json', label: '完整数据备份' },
        ]}
      />
    </div>

    <div class="card divide-y divide-line">
      <div class="flex items-center justify-between gap-4 px-3.5 py-2.5 text-sm">
        <span>包含楼中楼回复</span>
        <Switch checked={includeComments} label="包含楼中楼回复" onchange={(v) => (includeComments = v)} />
      </div>
      <div class="flex items-center justify-between gap-4 px-3.5 py-2.5 text-sm">
        <span>只看楼主</span>
        <Switch checked={lzOnly} label="只看楼主" onchange={(v) => (lzOnly = v)} />
      </div>
      <div class="flex items-center justify-between gap-4 px-3.5 py-2.5 text-sm">
        <span>内嵌图片（仅网页格式）</span>
        <Switch checked={inlineImages} label="内嵌图片" onchange={(v) => (inlineImages = v)} />
      </div>
    </div>

    <div class="flex items-center justify-between gap-3 rounded-lg border border-line bg-bg/60 px-3.5 py-3">
      <div class="min-w-0 flex-1">
        <p class="text-sm font-medium text-ink">打包整帖图片（ZIP）</p>
        <p class="mt-0.5 text-xs text-ink-3">最多 60 张</p>
      </div>
      <button
        type="button"
        class="btn shrink-0 gap-1.5 px-3 text-xs pointer-coarse:min-h-10"
        disabled={zipping || busy || syncing}
        onclick={() => void runExportImagesZip()}
      >
        <Images size={14} />{zipping ? '打包中…' : '下载图片包'}
      </button>
    </div>

    {#if lastResult}
      <div class="rounded-lg border border-line bg-bg/60 p-3 text-xs text-ink-2">
        <p>已抓取 {lastResult.pages_fetched} 页 · 共 {lastResult.posts_count} 条发言{#if lastResult.inlined_images > 0} · 内嵌图片 {lastResult.inlined_images} 张{/if}{#if lastResult.degraded_images > 0} · 降级链接 {lastResult.degraded_images} 张{/if}</p>
        {#if lastResult.warnings.length}
          <div class="mt-2 flex flex-col gap-1 text-warn-text">
            {#each lastResult.warnings as w, i (i)}
              <span class="flex items-start gap-1"><AlertTriangle size={12} class="mt-0.5 shrink-0" />{w}</span>
            {/each}
          </div>
        {/if}
      </div>
    {/if}
  </div>

  {#snippet footer()}
    <button type="button" class="btn pointer-coarse:min-h-10" onclick={onclose}>关闭</button>
    <button type="button" class="btn btn-primary pointer-coarse:min-h-10" disabled={busy || zipping || syncing} onclick={() => void runExport()}>
      <Download size={14} />{busy ? '正在生成存档…' : '导出并下载'}
    </button>
  {/snippet}
</Modal>
