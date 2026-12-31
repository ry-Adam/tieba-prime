<script lang="ts" generics="T extends string | number">
  import { scrollFade } from '$lib/utils/scroll-fade';

  interface Props {
    value: T;
    options: ReadonlyArray<{ value: T; label: string; count?: number; disabled?: boolean; title?: string }>;
    label: string;
    onchange?: (value: T) => void;
    size?: 'sm' | 'md';
    disabled?: boolean;
    /** 平分整行宽度 */
    full?: boolean;
  }
  let { value = $bindable(), options, label, onchange, size = 'md', disabled = false, full = false }: Props = $props();
</script>

<div
  role="radiogroup"
  aria-label={label}
  class="no-bar max-w-full overflow-x-auto rounded-lg border border-line bg-sunken p-0.5 {full ? 'flex w-full' : 'inline-flex w-fit'}"
  {@attach scrollFade}
>
  {#each options as option (option.value)}
    <button
      type="button"
      role="radio"
      aria-checked={value === option.value}
      disabled={disabled || option.disabled}
      title={option.title}
      class="flex shrink-0 items-center justify-center gap-1.5 rounded-md border whitespace-nowrap transition-colors disabled:cursor-not-allowed disabled:opacity-60 max-md:gap-1 {full ? 'flex-1' : ''} {size === 'sm'
        ? 'h-6 px-2 text-xs pointer-coarse:h-8 pointer-coarse:px-2.5'
        : 'h-7 px-3 text-sm max-md:px-2.5 max-md:text-xs pointer-coarse:h-9'} {value === option.value
        ? 'border-line-strong bg-raised font-medium text-accent-text shadow-[0_1px_2px_rgb(0_0_0/.08)]'
        : 'border-transparent text-ink-2 hover:text-ink'}"
      onclick={(e) => {
        value = option.value;
        onchange?.(option.value);
        e.currentTarget.scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: 'smooth' });
      }}
    >
      {option.label}
      {#if option.count}<span class="text-xs text-ink-3 tabular-nums">{option.count}</span>{/if}
    </button>
  {/each}
</div>
