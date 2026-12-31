<script lang="ts">
  import type { Snippet } from 'svelte';
  import InfoTip from './InfoTip.svelte';
  let {
    label,
    hint,
    tip,
    tipVariant = 'info',
    children,
    group = false,
  }: {
    label: string;
    hint?: string;
    tip?: string;
    tipVariant?: 'info' | 'warn';
    children: Snippet;
    group?: boolean;
  } = $props();
</script>

<!-- 一组按钮不能包在 label 里，否则点标题会误触第一个 -->
<svelte:element this={group ? 'div' : 'label'} class="block min-w-0 cursor-default" role={group ? 'group' : undefined} aria-label={group ? label : undefined}>
  <span class="mb-1 flex items-center gap-1.5 text-sm text-ink-2">
    <span>{label}</span>
    {#if tip}<InfoTip text={tip} variant={tipVariant} label="{label}说明" />{/if}
  </span>
  {@render children()}
  {#if hint}<span class="mt-1 block text-xs text-ink-3">{hint}</span>{/if}
</svelte:element>
