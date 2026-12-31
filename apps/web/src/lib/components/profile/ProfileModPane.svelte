<script lang="ts">
  import type { UserCard } from '$lib/types';
  import State from '../ui/State.svelte';
  import ModeratePanel from './ModeratePanel.svelte';

  let {
    card,
    modReady,
    modLoading,
    modError,
    error,
    preselectForum,
    onRetryMod,
    onRetryUser,
    onRefreshAfterModerate,
  }: {
    card: UserCard | null;
    modReady: boolean;
    modLoading: boolean;
    modError: string | null;
    error: string | null;
    preselectForum: boolean;
    onRetryMod: () => void;
    onRetryUser: () => void;
    onRefreshAfterModerate: () => Promise<void>;
  } = $props();
</script>

<div class="space-y-3">
  {#if card && (modReady || card.managed_forum_statuses.length)}
    {#if modLoading}<p class="text-xs text-ink-3">正在核查各吧状态…</p>{/if}
    {#if modError}
      <p class="flex items-center gap-2 rounded-lg bg-warn-soft px-3 py-2 text-xs text-warn-text">
        <span class="min-w-0 flex-1">各吧状态更新失败，当前显示的是之前的结果</span>
        <button type="button" class="shrink-0 underline pointer-coarse:min-h-9" onclick={onRetryMod}>重试</button>
      </p>
    {/if}
    {#key card.portrait}
      <ModeratePanel {card} open preselect={preselectForum} onrefresh={onRefreshAfterModerate} />
    {/key}
  {:else if modError || (error && !card)}
    <State
      compact
      title="各吧状态核查失败"
      text={modError ?? error ?? ''}
      retry={() => (card ? onRetryMod() : onRetryUser())}
    />
  {:else}
    <div class="skeleton h-40 rounded-xl" aria-busy="true"></div>
  {/if}
</div>
