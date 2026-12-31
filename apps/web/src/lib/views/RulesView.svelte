<script lang="ts">
  import DailyPatrolPanel from '$lib/components/patrol/DailyPatrolPanel.svelte';
  import PullToRefresh from '$lib/components/ui/PullToRefresh.svelte';
  import { data } from '$lib/stores/data.svelte';

  let refreshSeq = $state(0);

  async function handleRefresh() {
    await Promise.allSettled([
      data.forums.load(),
      data.presets.load(),
      data.loadPatrolStatus(),
    ]);
    refreshSeq += 1;
  }
</script>

<PullToRefresh class="scroll-y h-full bg-bg" onRefresh={handleRefresh}>
  <DailyPatrolPanel {refreshSeq} />
</PullToRefresh>
