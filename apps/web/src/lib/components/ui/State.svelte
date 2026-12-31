<script lang="ts">
  import type { Snippet } from 'svelte';
  import LoaderCircle from 'lucide-svelte/icons/loader-circle';
  import type { IconType } from '$lib/utils/icon';

  interface Props {
    title?: string;
    text?: string;
    icon?: IconType;
    loading?: boolean;
    retry?: () => void;
    children?: Snippet;
    compact?: boolean;
  }
  let { title, text, icon: Icon, loading = false, retry, children, compact = false }: Props = $props();
</script>

<div class="flex flex-col items-center justify-center px-6 text-center {compact ? 'py-8' : 'py-20'}">
  {#if loading}
    <LoaderCircle size={20} class="animate-spin text-ink-3" />
    <span class="sr-only">加载中</span>
  {:else}
    {#if Icon}<Icon size={24} class="mb-3 text-ink-3" />{/if}
    {#if title}<p class="font-medium">{title}</p>{/if}
    {#if text && text !== title}<p class="mt-1 max-w-80 text-sm text-pretty text-ink-3">{text}</p>{/if}
    {#if retry}<button class="btn mt-4" onclick={retry}>重试</button>{/if}
    {#if children}<div class="mt-4 flex flex-wrap justify-center gap-2">{@render children()}</div>{/if}
  {/if}
</div>
