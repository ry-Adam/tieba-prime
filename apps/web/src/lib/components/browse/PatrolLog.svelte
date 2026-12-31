<script lang="ts">
  import { data } from '$lib/stores/data.svelte';
  import { uniqueKey } from '$lib/utils/dedupe';
  import { workspace } from '$lib/stores/workspace.svelte';
  import { forumTitle, formatClockWithSeconds } from '$lib/utils/format';
  import { formatPatrolMessage } from '$lib/utils/labels';
  import Badge from '../ui/Badge.svelte';

  let { fid = null }: { fid?: number | null } = $props();
  const lines = $derived(fid === null ? data.patrolLog : data.patrolLog.filter((l) => l.fid === fid));
  const tone = (level: string) =>
    /err/i.test(level) ? 'text-danger-text' : /warn/i.test(level) ? 'text-warn-text' : 'text-ink-2';
  const clock = (at: number) => formatClockWithSeconds(at);
</script>

{#if lines.length}
  <ul class="scroll-y max-h-80 rounded-xl border border-line bg-sunken py-1.5 text-sm">
    {#each lines as line, __i (uniqueKey(line.id, __i))}
      {const formatted = $derived(formatPatrolMessage(line.message))}
      <li class="flex items-start gap-2.5 px-3.5 py-1.5">
        <time class="shrink-0 text-xs leading-5 text-ink-3 tabular-nums">{clock(line.at)}</time>
        <span class="flex min-w-0 flex-1 flex-wrap items-center gap-1.5 break-words {tone(line.level)}">
          {#if formatted.badge}<Badge tone={formatted.badgeTone}>{formatted.badge}</Badge>{/if}
          <span>{#if fid === null}{forumTitle(line.fname)}：{/if}{formatted.text}</span>
        </span>
        {#if line.tid}
          {const tid = $derived(line.tid)}
          <button class="link shrink-0 pointer-coarse:-my-2 pointer-coarse:min-w-9 pointer-coarse:py-2" onclick={() => workspace.openThread({ tid, fid: line.fid, pid: line.pid })}>查看</button>
        {/if}
      </li>
    {/each}
  </ul>
{:else}
  <p class="rounded-xl border border-dashed border-line-strong px-4 py-6 text-center text-sm text-ink-3">暂无巡检动态</p>
{/if}
