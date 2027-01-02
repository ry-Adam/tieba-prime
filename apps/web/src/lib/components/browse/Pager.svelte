<script lang="ts">
  import ChevronLeft from 'lucide-svelte/icons/chevron-left';
  import ChevronRight from 'lucide-svelte/icons/chevron-right';
  import Select from '$lib/components/ui/Select.svelte';
  interface Props {
    page: number;
    total?: number;
    more: boolean;
    disabled?: boolean;
    onpage: (page: number) => void;
  }
  let { page, total, more, disabled = false, onpage }: Props = $props();
  const pageOptions = $derived(
    total && total > 1
      ? Array.from({ length: total }, (_, i) => ({ value: i + 1, label: `第 ${i + 1} / ${total} 页` }))
      : [],
  );
</script>

{#if page > 1 || more}
  <nav aria-label="翻页" class="flex items-center justify-center gap-1.5 py-5 text-sm">
    <button class="btn btn-icon" aria-label="上一页" disabled={disabled || page <= 1} onclick={() => onpage(page - 1)}><ChevronLeft size={16} /></button>
    {#if total && total > 1}
      <Select
        class="w-auto min-w-[7.5rem] tabular-nums"
        ariaLabel="跳到第几页"
        title="跳转页码"
        value={page}
        options={pageOptions}
        {disabled}
        onchange={(v) => onpage(Number(v))}
      />
    {:else}<span class="px-2 text-ink-2 tabular-nums">第 {page} 页</span>{/if}
    <button class="btn btn-icon" aria-label="下一页" disabled={disabled || !more} onclick={() => onpage(page + 1)}><ChevronRight size={16} /></button>
  </nav>
{/if}
