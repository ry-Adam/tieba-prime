<script lang="ts">
  import { data } from '$lib/stores/data.svelte';
  import type { AuditEvent, LoopBanTask, UserCard, UserLocalNote } from '$lib/types';
  import { uniqueKey } from '$lib/utils/dedupe';
  import { forumTitle, fullTime } from '$lib/utils/format';
  import { formatAuditEvent, loopStatus } from '$lib/utils/labels';
  import Badge from '../ui/Badge.svelte';
  import NoteEditor from './NoteEditor.svelte';
  import { formatBlockRemaining } from './profile-helpers';

  let {
    shownCard,
    note,
    showMod,
    blockedForums,
    userLoops,
    userBanLogs,
    banLogsError,
    onNoteSaved,
    onRetryBanLogs,
  }: {
    shownCard: UserCard;
    note: UserLocalNote | null;
    showMod: boolean;
    blockedForums: UserCard['managed_forum_statuses'];
    userLoops: LoopBanTask[];
    userBanLogs: AuditEvent[];
    banLogsError: string | null;
    onNoteSaved: (saved: UserLocalNote) => void;
    onRetryBanLogs: () => void;
  } = $props();
</script>

<div class="space-y-3">
  {#key shownCard.portrait}
    <NoteEditor card={{ ...shownCard, local_note: note }} onsaved={onNoteSaved} />
  {/key}
  {#if showMod}
    <section class="card px-4 py-3">
      <div class="flex items-center justify-between gap-2">
        <h4 class="text-sm font-medium">封禁记录</h4>
        {#if note && note.violation_count > 0}<span class="text-xs text-ink-3">累计违规 {note.violation_count} 次</span>{/if}
      </div>
      {#if blockedForums.length || userLoops.length || userBanLogs.length}
        <ul class="mt-2 divide-y divide-line text-sm">
          {#each blockedForums as f, __i (uniqueKey(f.fid, __i))}
            <li class="flex items-center gap-2 py-2">
              <span class="min-w-0 flex-1 truncate">{forumTitle(f.fname)}</span>
              <Badge tone="danger">
              {formatBlockRemaining(f) ? `封禁中 · ${formatBlockRemaining(f)}` : '封禁中'}
            </Badge>
            </li>
          {/each}
          {#each userLoops as t, __i (uniqueKey(t.id, __i))}
            <li class="flex items-center gap-2 py-2">
              <span class="min-w-0 flex-1">
                {forumTitle(t.fname)}<span class="block text-xs text-ink-3">每次 {t.day} 天，已执行 {t.executed_rounds} 次</span>
              </span>
              <Badge tone={loopStatus[t.status].tone}>{loopStatus[t.status].label}</Badge>
            </li>
          {/each}
          {#each userBanLogs as log, __i (uniqueKey(log.id, __i))}
            {const line = $derived(formatAuditEvent(log.action, log.target, data.forums.value))}
            <li class="py-2">
              <span class="block text-sm text-ink">{line.text}{#if line.forumLabel} · {line.forumLabel}{/if}</span>
              <span class="block text-xs text-ink-3">{fullTime(log.created_at)}</span>
            </li>
          {/each}
        </ul>
      {:else}
        <p class="mt-2 text-sm text-ink-3">暂无封禁记录</p>
      {/if}
      {#if banLogsError}
        <p class="mt-2 text-xs text-ink-3">
          操作记录加载失败 <button type="button" class="link pointer-coarse:min-h-9" onclick={onRetryBanLogs}>重试</button>
        </p>
      {/if}
    </section>
  {/if}
</div>
