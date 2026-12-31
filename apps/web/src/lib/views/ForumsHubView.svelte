<script lang="ts">
  import ForumsHubContent from '$lib/components/home/ForumsHubContent.svelte';
  import PullToRefresh from '$lib/components/ui/PullToRefresh.svelte';
  import { data } from '$lib/stores/data.svelte';
</script>

<PullToRefresh
  class="@container scroll-y h-full w-full min-w-0 max-w-full overflow-x-hidden bg-bg max-md:bg-panel"
  onRefresh={() => Promise.all([data.forums.load(), data.loadSignForums(true)])}
>
  <div
    class="mx-auto min-h-full w-full min-w-0 max-w-[1040px] overflow-x-hidden px-5 pt-4 pb-10 max-md:px-0 max-md:pt-2.5 max-md:pb-6"
  >
    <ForumsHubContent />
  </div>
</PullToRefresh>
