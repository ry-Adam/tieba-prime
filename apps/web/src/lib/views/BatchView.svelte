<script lang="ts">
  import BatchBanPane from '$lib/components/batch/BatchBanPane.svelte';
  import LoopBanPane from '$lib/components/batch/LoopBanPane.svelte';
  import Segmented from '$lib/components/ui/Segmented.svelte';
  import { data } from '$lib/stores/data.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import { workspace } from '$lib/stores/workspace.svelte';

  $effect(() => {
    data.loops.ensure();
  });

  const activeLoopCount = $derived(
    data.loops.value.filter((item) => item.status === 'active').length,
  );
  const options = $derived([
    { value: 'batch' as const, label: '批量封禁' },
    { value: 'loop' as const, label: '循环封禁', count: activeLoopCount || undefined },
  ]);
</script>

<div class="flex h-full flex-col bg-panel">
  <div class="scroll-y min-h-0 flex-1">
    <div class="mx-auto max-w-[1040px] px-7 pt-6 pb-[calc(36px+env(safe-area-inset-bottom))] max-md:px-4 max-md:pt-4">
      <div class="mb-5 max-md:mb-4">
        <Segmented
          bind:value={workspace.batchSection}
          label="封禁方式"
          {options}
          full={ui.mobile}
        />
      </div>
      {#if workspace.batchSection === 'batch'}<BatchBanPane />{:else}<LoopBanPane />{/if}
    </div>
  </div>
</div>
