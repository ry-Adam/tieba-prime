<script lang="ts">
  import X from 'lucide-svelte/icons/x';
  import { isImeComposing } from '$lib/utils/keyboard';
  import { splitList } from '$lib/utils/format';

  interface Props {
    values: string[];
    label: string;
    placeholder?: string;
    /** 正则里可能带逗号，逐条录入不拆分 */
    raw?: boolean;
  }
  let { values = $bindable(), label, placeholder = '输入后按回车', raw = false }: Props = $props();
  let draft = $state('');

  function commit() {
    const next = raw ? [draft.trim()].filter(Boolean) : splitList(draft);
    if (next.length) values = [...new Set([...values, ...next])];
    draft = '';
  }
</script>

<div
  class="flex min-h-8 w-full flex-wrap items-center gap-1 rounded-lg border border-line bg-raised p-1 focus-within:border-accent hover:border-line-strong"
>
  {#each values as value (value)}
    <span class="inline-flex h-6 pointer-coarse:h-9 max-w-full items-center gap-0.5 rounded-md bg-sunken pr-0.5 pl-2 text-sm">
      <span class="truncate {raw ? 'font-mono text-xs' : ''}">{value}</span>
      <button
        type="button"
        class="flex size-5 items-center justify-center rounded-sm text-ink-3 hover:text-ink pointer-coarse:h-9 pointer-coarse:w-9"
        aria-label="移除 {value}"
        onclick={() => (values = values.filter((v) => v !== value))}><X size={12} /></button
      >
    </span>
  {/each}
  <input
    bind:value={draft}
    aria-label={label}
    placeholder={values.length ? '' : placeholder}
    class="h-6 min-w-24 flex-1 bg-transparent px-1.5 text-sm outline-none pointer-coarse:h-9 pointer-coarse:text-[16px]"
    onkeydown={(e) => {
      if (isImeComposing(e)) return;
      if (e.key === 'Enter' || (!raw && (e.key === ',' || e.key === '，'))) {
        e.preventDefault();
        commit();
      } else if (e.key === 'Backspace' && !draft) values = values.slice(0, -1);
    }}
    onblur={commit}
  />
</div>
