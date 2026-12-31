<script lang="ts">
  import type { Snippet } from 'svelte';
  let { tone = 'neutral', wrap = false, children }: { tone?: string; wrap?: boolean; children: Snippet } = $props();
  const TONES: Record<string, string> = {
    neutral: 'bg-sunken text-ink-2',
    info: 'bg-accent-soft text-accent-text',
    warn: 'bg-warn-soft text-warn-text',
    danger: 'bg-danger-soft text-danger-text',
    success: 'bg-ok-soft text-ok-text',
  };
</script>

<span
  class="inline-flex shrink-0 items-center rounded-md text-xs dark:ring-1 dark:ring-inset dark:ring-current/15 {wrap
    ? 'max-w-full px-2 py-0.5 leading-snug'
    : 'h-5 max-w-44 px-1.5'} {TONES[tone] ?? TONES.neutral}"
  ><span class={wrap ? 'break-words' : 'truncate'}>{@render children()}</span></span
>
