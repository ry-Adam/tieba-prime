<script lang="ts">
  import Clock from 'lucide-svelte/icons/clock';
  import Trash2 from 'lucide-svelte/icons/trash-2';
  import { uniqueKey } from '$lib/utils/dedupe';

  interface Props {
    history: string[];
    onSelect: (item: string) => void;
    onClear: () => void;
  }

  let { history, onSelect, onClear }: Props = $props();
</script>

<div class="mt-6 space-y-5 px-1">
  {#if history.length > 0}
    <section>
      <div class="mb-2.5 flex flex-wrap items-center justify-between gap-2">
        <h2 class="flex items-center gap-1.5 text-[13px] font-medium text-ink-2">
          <Clock size={14} class="text-ink-3" />
          <span>最近搜索</span>
        </h2>
        <button
          type="button"
          class="inline-flex items-center gap-1 rounded-md px-2 py-1 text-xs text-ink-3 transition-colors hover:bg-hover hover:text-ink-2"
          onclick={onClear}
        >
          <Trash2 size={12} />
          <span>清空历史</span>
        </button>
      </div>
      <div class="flex flex-wrap gap-2">
        {#each history as item, __i (uniqueKey(item, __i))}
          <button
            type="button"
            class="rounded-full border border-line bg-sunken/70 px-3 py-1.5 text-[13px] text-ink-2 transition-colors hover:border-line-strong hover:bg-panel hover:text-ink"
            onclick={() => onSelect(item)}
          >
            {item}
          </button>
        {/each}
      </div>
    </section>
  {/if}
</div>
