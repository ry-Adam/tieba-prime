<script lang="ts">
  import { ui } from '$lib/stores/ui.svelte';
  import { CATEGORY, INTERACTIONS, type Category } from './messages-helpers.svelte';

  interface PreviewSummary {
    text: string;
    time: string;
    loading?: boolean;
  }

  interface Props {
    selected: Category | null;
    overviewKeys: Category[];
    unreadFor: (key: Category) => number;
    previewOf: (key: Category) => PreviewSummary;
    onOpen: (key: Category) => void;
  }

  let { selected, overviewKeys, unreadFor, previewOf, onOpen }: Props = $props();
</script>

{#snippet badge(count: number)}
  {#if count > 0}
    <span class="min-w-4 shrink-0 rounded-full bg-danger px-1 text-center text-[10px] leading-4 font-semibold text-white tabular-nums">
      {count > 99 ? '99+' : count}
    </span>
  {/if}
{/snippet}

<!-- 顶部四格互动入口：点赞、回复、@、粉丝 -->
<div class="grid grid-cols-4 border-b border-line/70 px-1 py-3">
  {#each INTERACTIONS as key (key)}
    {const meta = $derived(CATEGORY[key])}
    {const Icon = $derived(meta.icon)}
    {const active = $derived(!ui.mobile && selected === key)}
    <button
      type="button"
      class="flex flex-col items-center gap-1.5 rounded-xl px-1 py-1.5 transition-colors hover:bg-hover {active ? 'bg-accent-soft/70' : ''}"
      aria-current={active ? 'page' : undefined}
      data-testid="msg-cat-{key}"
      onclick={() => onOpen(key)}
    >
      <span class="relative flex size-10 items-center justify-center rounded-full {meta.tone}">
        <Icon size={18} strokeWidth={2} />
        {#if unreadFor(key) > 0}
          <span class="absolute -top-0.5 -right-0.5 flex">{@render badge(unreadFor(key))}</span>
        {/if}
      </span>
      <span class="text-[12px] leading-none {active ? 'font-semibold text-accent-text' : 'text-ink-2'}">{meta.label}</span>
    </button>
  {/each}
</div>

<!-- 通知与私信列表 -->
<ul class="divide-y divide-line/60">
  {#each overviewKeys as key (key)}
    {const meta = $derived(CATEGORY[key])}
    {const Icon = $derived(meta.icon)}
    {const info = $derived(previewOf(key))}
    {const count = $derived(unreadFor(key))}
    {const active = $derived(!ui.mobile && selected === key)}
    <li>
      <button
        type="button"
        class="flex w-full items-center gap-3 px-4 py-3 text-left transition-colors hover:bg-hover {active ? 'bg-accent-soft/60' : ''}"
        aria-current={active ? 'page' : undefined}
        data-testid="msg-cat-{key}"
        onclick={() => onOpen(key)}
      >
        <span class="flex size-10 shrink-0 items-center justify-center rounded-full {meta.tone}">
          <Icon size={19} strokeWidth={1.9} />
        </span>
        <div class="min-w-0 flex-1">
          <div class="flex items-center justify-between gap-2">
            <span class="truncate text-[14px] font-medium {active ? 'text-accent-text' : 'text-ink'}">{meta.label}</span>
            {#if info.time}
              <span class="shrink-0 text-[11px] text-ink-3 tabular-nums">{info.time}</span>
            {/if}
          </div>
          <div class="mt-0.5 flex items-center justify-between gap-2">
            {#if info.loading}
              <span class="my-0.5 block h-3.5 w-28 animate-pulse rounded-sm bg-ink/10 dark:bg-white/[0.08]" aria-label="加载中"></span>
            {:else}
              <span class="min-w-0 flex-1 truncate text-[12.5px] text-ink-3">{info.text}</span>
            {/if}
            {@render badge(count)}
          </div>
        </div>
      </button>
    </li>
  {/each}
</ul>
