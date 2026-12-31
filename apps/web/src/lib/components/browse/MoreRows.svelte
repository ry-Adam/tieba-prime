<script lang="ts" generics="T">
  import type { PagedList } from '$lib/stores/paged.svelte';
  let { list }: { list: PagedList<T> } = $props();
</script>

<div class="flex flex-col items-center gap-2 px-5 py-5 text-sm text-ink-3">
  {#if list.error}<p class="text-danger-text" role="alert">{list.error}</p>{/if}
  {#if list.ended}<p class="text-xs">没有更多了</p>
  {:else}<button class="btn" disabled={list.loading} onclick={() => list.more()}>{list.loading ? '正在加载…' : list.error ? '重试' : '加载更多'}</button>{/if}
</div>
