<script lang="ts">
  import DailyPatrolPanel from '$lib/components/patrol/DailyPatrolPanel.svelte';
  import PatrolLog from './PatrolLog.svelte';
  import type { Forum } from '$lib/types';

  let { forum }: { forum: Forum } = $props();
</script>

<div class="pb-10">
  <DailyPatrolPanel lockedForum={forum} />
  <section class="mx-auto max-w-[820px] px-5 max-md:px-4">
    <h3 class="mb-2 px-1 text-xs font-semibold text-ink-2">实时动态</h3>
    <PatrolLog fid={forum.fid} />
  </section>
</div>
