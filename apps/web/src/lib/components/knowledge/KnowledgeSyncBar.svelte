<script lang="ts">
  import RefreshCw from 'lucide-svelte/icons/refresh-cw';
  import RotateCcw from 'lucide-svelte/icons/rotate-ccw';
  import { api, errorText } from '$lib/api';
  import { ui } from '$lib/stores/ui.svelte';
  import type { KnowledgeSyncStatus } from '$lib/types';
  import Badge from '../ui/Badge.svelte';
  import Switch from '../ui/Switch.svelte';

  let {
    compact = false,
    onSynced,
  }: {
    compact?: boolean;
    onSynced?: () => void | Promise<unknown>;
  } = $props();

  let status = $state<KnowledgeSyncStatus | null>(null);
  let syncUrl = $state('');
  let autoSync = $state(false);
  let loading = $state(true);
  let saving = $state(false);
  let syncing = $state(false);
  let resetting = $state(false);
  let loadError = $state('');

  const busy = $derived(saving || syncing || resetting);
  const hasSynced = $derived(
    Boolean(status && (status.synced_pack_count > 0 || status.synced_playbook_count > 0)),
  );
  const packCount = $derived(status ? status.builtin_pack_count + status.synced_pack_count : 0);
  const playbookCount = $derived(
    status ? status.builtin_playbook_count + status.synced_playbook_count : 0,
  );
  const versionLabel = $derived(
    hasSynced && status?.active_bundle_version
      ? `已同步 v${status.active_bundle_version.replace(/^v/i, '')}`
      : '内置基线',
  );

  function applyStatus(next: KnowledgeSyncStatus) {
    status = next;
    syncUrl = next.sync_url ?? '';
    autoSync = next.auto_sync_enabled;
    loadError = '';
  }

  async function loadStatus() {
    loading = true;
    loadError = '';
    try {
      applyStatus(await api.knowledgeSyncStatus());
    } catch (e) {
      loadError = errorText(e) || '同步状态加载失败';
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    void loadStatus();
  });

  async function saveConfig(overrideAuto?: boolean) {
    if (busy) return;
    saving = true;
    try {
      const nextAuto = overrideAuto ?? autoSync;
      const trimmed = syncUrl.trim();
      const next = await api.updateKnowledgeSyncConfig({
        sync_url: trimmed ? trimmed : null,
        auto_sync_enabled: nextAuto,
      });
      applyStatus(next);
      ui.toast('同步配置已保存', 'success');
    } catch (e) {
      const msg = errorText(e);
      if (msg) ui.toast(msg, 'danger');
    } finally {
      saving = false;
    }
  }

  async function syncNow() {
    if (busy) return;
    syncing = true;
    try {
      const trimmed = syncUrl.trim();
      const next = await api.syncKnowledgeNow({
        sync_url: trimmed ? trimmed : null,
      });
      applyStatus(next);
      if (next.last_sync_error) {
        ui.toast(next.last_sync_error, 'danger');
      } else {
        ui.toast('词库与指南同步完成', 'success');
        await onSynced?.();
      }
    } catch (e) {
      const msg = errorText(e);
      if (msg) ui.toast(msg, 'danger');
    } finally {
      syncing = false;
    }
  }

  async function resetToBuiltin() {
    if (busy || !hasSynced) return;
    const { ok } = await ui.ask({
      title: '恢复内置词库与指南？',
      body: '将移除已同步的远端词库包并覆盖回内置基线版本。',
      okLabel: '确认恢复内置',
      danger: true,
    });
    if (!ok || busy || !hasSynced) return;
    resetting = true;
    try {
      const next = await api.resetKnowledgeSync();
      applyStatus(next);
      ui.toast('已恢复内置词库与指南', 'success');
      await onSynced?.();
    } catch (e) {
      const msg = errorText(e);
      if (msg) ui.toast(msg, 'danger');
    } finally {
      resetting = false;
    }
  }
</script>

<div
  class={compact
    ? 'flex flex-col gap-1.5 rounded-lg border border-line bg-panel px-2.5 py-2'
    : 'card flex flex-col gap-2.5 px-4 py-3'}
  data-testid="knowledge-sync-bar"
>
  <div class="flex flex-wrap items-center gap-1.5">
    {#if loading && !status}
      <span class="text-xs text-ink-3">读取同步状态…</span>
    {:else if loadError && !status}
      <span class="text-xs text-danger-text">{loadError}</span>
      <button type="button" class="btn btn-quiet h-6 px-2 text-xs" onclick={() => void loadStatus()}>
        重试
      </button>
    {:else if status}
      <Badge tone={hasSynced ? 'success' : 'neutral'}>{versionLabel}</Badge>
      <Badge>{packCount} 套词库 · {playbookCount} 套指南</Badge>
      {#if status.last_sync_error}
        <span
          class="min-w-0 truncate text-xs text-danger-text"
          title={status.last_sync_error}
          data-testid="knowledge-sync-error"
        >
          {status.last_sync_error}
        </span>
      {/if}
    {/if}
  </div>

  <div class="flex flex-wrap items-center gap-1.5">
    <input
      type="url"
      class="field {compact ? 'h-7' : 'h-8'} min-w-[180px] flex-1 px-2.5 text-xs"
      bind:value={syncUrl}
      placeholder="https://.../bundle.json"
      aria-label="词库同步地址"
      disabled={busy}
      data-testid="knowledge-sync-url"
    />
    <div class="flex shrink-0 items-center gap-1.5 px-1 text-xs text-ink-2">
      <Switch
        checked={autoSync}
        label="自动同步"
        disabled={busy}
        onchange={(checked) => {
          autoSync = checked;
          void saveConfig(checked);
        }}
      />
      <span class="whitespace-nowrap">自动同步</span>
    </div>
    <button
      type="button"
      class="btn {compact ? 'h-7 px-2.5' : 'h-8 px-3'} text-xs whitespace-nowrap"
      disabled={busy}
      data-testid="knowledge-sync-save-btn"
      onclick={() => void saveConfig()}
    >
      {saving ? '保存中…' : '保存'}
    </button>
    <button
      type="button"
      class="btn btn-primary {compact ? 'h-7 px-2.5' : 'h-8 px-3'} gap-1 text-xs whitespace-nowrap"
      disabled={busy}
      data-testid="knowledge-sync-now-btn"
      onclick={() => void syncNow()}
    >
      <RefreshCw size={12} class={syncing ? 'animate-spin' : ''} />
      <span>{syncing ? '同步中…' : '立即同步'}</span>
    </button>
    {#if hasSynced}
      <button
        type="button"
        class="btn {compact ? 'h-7 px-2.5' : 'h-8 px-3'} gap-1 text-xs whitespace-nowrap"
        disabled={busy}
        data-testid="knowledge-sync-reset-btn"
        onclick={() => void resetToBuiltin()}
      >
        <RotateCcw size={12} />
        <span>{resetting ? '恢复中…' : '恢复内置'}</span>
      </button>
    {/if}
  </div>
</div>
