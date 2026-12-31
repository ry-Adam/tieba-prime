<script lang="ts">
  import ChevronRight from 'lucide-svelte/icons/chevron-right';
  import Download from 'lucide-svelte/icons/download';
  import ExternalLink from 'lucide-svelte/icons/external-link';
  import RefreshCw from 'lucide-svelte/icons/refresh-cw';
  import { desktop } from '$lib/desktop-bridge';
  import { mobile } from '$lib/mobile-bridge';
  import { updateStore } from '$lib/stores/update.svelte';
  import { formatBytes } from '$lib/utils/update';
  import Badge from '../ui/Badge.svelte';
  import Switch from '../ui/Switch.svelte';
  import Section from './Section.svelte';

  let mirrorDraft = $state('');
  let mirrorSaving = $state(false);
  let mirrorSynced = $state(false);

  $effect(() => {
    if (!updateStore.prefsLoaded) {
      void updateStore.loadPrefs().then((loaded) => {
        if (!mirrorSynced) {
          mirrorDraft = loaded.mirror_prefix ?? '';
          mirrorSynced = true;
        }
      });
    } else if (!mirrorSynced) {
      mirrorDraft = updateStore.prefs.mirror_prefix ?? '';
      mirrorSynced = true;
    }
  });

  const res = $derived(updateStore.result);
  const showUpdateCard = $derived(
    Boolean(res && res.has_update && res.latest_version && res.latest_version !== updateStore.prefs.skipped_version),
  );
  const primaryActionLabel = $derived(
    desktop.available && res?.recommended_asset
      ? '下载并安装'
      : mobile.available
        ? '下载 APK'
        : '前往下载',
  );
  const progressPercent = $derived(
    updateStore.progress ? Math.min(100, Math.max(0, Math.round(updateStore.progress.percent))) : 0,
  );
  const phaseLabel = $derived.by(() => {
    const p = updateStore.progress;
    if (!p) return '';
    if (p.phase === 'downloading') return p.message || '正在下载…';
    if (p.phase === 'verifying') return p.message || '正在校验文件…';
    if (p.phase === 'launching') return p.message || '正在启动安装包…';
    if (p.phase === 'done') return p.message || '下载完成';
    return p.message || '下载失败';
  });

  function formatPublishedDate(value: string | null): string {
    if (!value) return '';
    const d = new Date(value);
    if (Number.isNaN(d.getTime())) return value;
    return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
  }

  async function saveMirror(nextValue: string | null) {
    if (mirrorSaving) return;
    mirrorSaving = true;
    try {
      const cleaned = nextValue?.trim() || null;
      const ok = await updateStore.updatePrefs({ mirror_prefix: cleaned });
      if (ok) mirrorDraft = cleaned ?? '';
    } finally {
      mirrorSaving = false;
    }
  }
</script>

<Section title="版本与更新">
  <div class="card divide-y divide-line">
    <div class="flex flex-wrap items-center justify-between gap-2.5 p-4">
      <div class="flex min-w-0 flex-wrap items-center gap-2">
        <span class="text-sm font-medium tabular-nums">
          {updateStore.currentVersion}
        </span>
        {#if res}
          {#if res.status === 'update_available' && res.latest_version}
            <Badge tone="info">发现新版本 {res.latest_version.startsWith('v') ? res.latest_version : `v${res.latest_version}`}</Badge>
          {:else if res.status === 'up_to_date'}
            <Badge tone="success">已是最新</Badge>
          {:else if res.status === 'no_release'}
            <Badge tone="neutral">暂未发布</Badge>
          {:else if res.status === 'error'}
            <Badge tone="danger">检查失败</Badge>
          {/if}
        {/if}
      </div>
      <div class="flex shrink-0 items-center gap-2">
        <button
          type="button"
          class="btn h-8 px-3 text-xs"
          disabled={updateStore.checking}
          onclick={() => void updateStore.manualCheck()}
        >
          <RefreshCw size={13} class={updateStore.checking ? 'animate-spin' : ''} />
          {updateStore.checking ? '检查中…' : '检查更新'}
        </button>
        <button
          type="button"
          class="btn btn-quiet h-8 px-2.5 text-xs"
          onclick={() => void updateStore.openReleasePage()}
        >
          发布页
          <ExternalLink size={12} />
        </button>
      </div>
    </div>

    {#if showUpdateCard && res}
      <div class="space-y-3 bg-accent-soft/25 p-4">
        <div class="flex flex-wrap items-baseline justify-between gap-2">
          <h4 class="text-sm font-semibold text-ink">
            {res.release_name || (res.latest_version?.startsWith('v') ? res.latest_version : `v${res.latest_version}`)}
          </h4>
          {#if res.published_at}
            <span class="text-xs text-ink-3 tabular-nums">{formatPublishedDate(res.published_at)}</span>
          {/if}
        </div>

        {#if res.release_notes}
          <p class="max-h-44 overflow-y-auto rounded-lg bg-panel px-3 py-2 text-xs leading-relaxed whitespace-pre-line text-ink-2">
            {res.release_notes}
          </p>
        {/if}

        {#if res.recommended_asset}
          <div class="flex flex-wrap items-center justify-between gap-2 text-xs text-ink-3">
            <span class="min-w-0 truncate font-medium text-ink-2">{res.recommended_asset.name}</span>
            <span class="shrink-0 tabular-nums">{formatBytes(res.recommended_asset.size)}</span>
          </div>
        {/if}

        {#if updateStore.downloading || updateStore.progress?.phase === 'error'}
          <div class="space-y-1.5">
            <div class="flex items-center justify-between gap-2 text-xs">
              <span class={updateStore.progress?.phase === 'error' ? 'text-danger-text' : 'text-ink-2'}>{phaseLabel}</span>
              <span class="shrink-0 tabular-nums text-ink-3">{progressPercent}%</span>
            </div>
            <div class="h-1.5 w-full overflow-hidden rounded-full bg-sunken">
              <div
                class="h-full rounded-full transition-all {updateStore.progress?.phase === 'error' ? 'bg-danger' : 'bg-accent'}"
                style="width: {progressPercent}%"
              ></div>
            </div>
          </div>
        {/if}

        <div class="flex flex-wrap items-center gap-2 pt-0.5">
          <button
            type="button"
            class="btn btn-primary h-8 px-3.5 text-xs"
            disabled={updateStore.downloading}
            onclick={() => void updateStore.triggerDownload()}
          >
            <Download size={13} />
            {updateStore.downloading ? '正在处理…' : primaryActionLabel}
          </button>
          <button
            type="button"
            class="btn btn-quiet h-8 px-3 text-xs text-ink-3"
            disabled={updateStore.downloading}
            onclick={() => void updateStore.skipCurrentUpdate()}
          >
            忽略此版本
          </button>
        </div>
      </div>
    {/if}

    <div class="flex items-center justify-between gap-4 p-4">
      <h4 class="min-w-0 flex-1 font-medium">启动时自动检查更新</h4>
      <Switch
        checked={updateStore.prefs.auto_check}
        label="启动时自动检查更新"
        onchange={(v) => void updateStore.updatePrefs({ auto_check: v })}
      />
    </div>

    <details class="group p-4">
      <summary class="flex cursor-pointer list-none items-center gap-1.5 text-xs font-medium text-ink-3 hover:text-ink">
        <ChevronRight size={13} class="transition-transform group-open:rotate-90" />
        GitHub 下载加速前缀（可选）
      </summary>
      <div class="mt-3 flex flex-wrap items-center gap-2">
        <input
          type="url"
          class="field min-w-0 flex-1 text-xs"
          placeholder="留空则直连 GitHub Release"
          bind:value={mirrorDraft}
        />
        <button
          type="button"
          class="btn h-8 shrink-0 px-3 text-xs"
          disabled={mirrorSaving}
          onclick={() => void saveMirror(mirrorDraft)}
        >
          保存
        </button>
        {#if mirrorDraft.trim() || updateStore.prefs.mirror_prefix}
          <button
            type="button"
            class="btn btn-quiet h-8 shrink-0 px-2.5 text-xs text-ink-3"
            disabled={mirrorSaving}
            onclick={() => void saveMirror(null)}
          >
            清空
          </button>
        {/if}
      </div>
    </details>
  </div>
</Section>
