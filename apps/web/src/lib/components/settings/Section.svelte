<script lang="ts">
  import type { Snippet } from 'svelte';
  import InfoTip from '../ui/InfoTip.svelte';
  let {
    title,
    hint,
    tip,
    tipVariant = 'info',
    action,
    children,
  }: {
    title: string;
    hint?: string;
    tip?: string;
    tipVariant?: 'info' | 'warn';
    action?: Snippet;
    children: Snippet;
  } = $props();
</script>

<section class="mb-10">
  <div class="mb-3 flex flex-wrap items-end gap-3">
    <div class="min-w-0 flex-[1_1_12rem]">
      <div class="flex items-center gap-1.5">
        <h2 class="text-lg font-semibold">{title}</h2>
        {#if tip}<InfoTip text={tip} variant={tipVariant} label="{title}说明" />{/if}
      </div>
      {#if hint}<p class="text-sm text-pretty text-ink-3">{hint}</p>{/if}
    </div>
    {@render action?.()}
  </div>
  {@render children()}
</section>
