<script lang="ts">
  import { tick, type Snippet } from 'svelte';
  import Check from 'lucide-svelte/icons/check';
  import ChevronDown from 'lucide-svelte/icons/chevron-down';
  import Search from 'lucide-svelte/icons/search';
  import X from 'lucide-svelte/icons/x';
  import { filterSearchableOptions, type SearchableOption } from './rp-display';

  let {
    options,
    value,
    placeholder = '请选择',
    searchPlaceholder = '搜索…',
    emptyText = '无匹配项',
    maxVisible = 50,
    compact = false,
    shape = 'rounded',
    disabled = false,
    onchange,
    footer,
  }: {
    options: readonly SearchableOption[];
    value: string;
    placeholder?: string;
    searchPlaceholder?: string;
    emptyText?: string;
    maxVisible?: number;
    compact?: boolean;
    shape?: 'rounded' | 'pill';
    disabled?: boolean;
    onchange: (value: string) => void;
    footer?: Snippet<[() => void]>;
  } = $props();

  const id = $props.id();
  let open = $state(false);
  let query = $state('');
  let activeIndex = $state(-1);
  let trigger: HTMLButtonElement;
  let popup: HTMLDivElement;
  let searchInput = $state<HTMLInputElement>();

  const selected = $derived(options.find((option) => option.value === value));
  const results = $derived(open ? filterSearchableOptions(options, query, maxVisible) : { items: [], remaining: 0 });
  const active = $derived(results.items[activeIndex]);

  function positionPopup() {
    const rect = trigger.getBoundingClientRect();
    const viewport = window.visualViewport;
    const left = viewport?.offsetLeft ?? 0;
    const top = viewport?.offsetTop ?? 0;
    const width = viewport?.width ?? window.innerWidth;
    const height = viewport?.height ?? window.innerHeight;
    const panelWidth = Math.min(Math.max(rect.width, 240), width - 16);
    const below = top + height - rect.bottom - 12;
    const above = rect.top - top - 12;
    const alignAbove = below < 220 && above > below;

    popup.style.width = `${panelWidth}px`;
    popup.style.left = `${Math.max(left + 8, Math.min(rect.left, left + width - panelWidth - 8))}px`;
    popup.style.maxHeight = `${Math.max(0, Math.min(360, alignAbove ? above : below))}px`;
    popup.style.top = `${alignAbove ? rect.top - 4 : rect.bottom + 4}px`;
    popup.style.transform = alignAbove ? 'translateY(-100%)' : '';
  }

  function dismiss(restoreFocus = false) {
    if (!open) return;
    if (typeof popup.hidePopover === 'function' && popup.matches(':popover-open')) popup.hidePopover();
    open = false;
    if (restoreFocus) trigger.focus();
  }

  function revealActive() {
    void tick().then(() => {
      if (open) document.getElementById(`${id}-option-${activeIndex}`)?.scrollIntoView({ block: 'nearest' });
    });
  }

  async function show(direction?: number) {
    if (disabled || open) return;
    query = '';
    open = true;
    const selectedIndex = results.items.findIndex((option) => option.value === value);
    activeIndex = selectedIndex >= 0 ? selectedIndex : direction === -1 ? results.items.length - 1 : 0;
    await tick();
    if (!open || !popup.isConnected) return;
    positionPopup();
    popup.showPopover?.();
    searchInput?.focus({ preventScroll: true });
    revealActive();
  }

  function choose(option: SearchableOption) {
    dismiss(true);
    if (option.value !== value) onchange(option.value);
  }

  function onTriggerKeydown(event: KeyboardEvent) {
    if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return;
    event.preventDefault();
    void show(event.key === 'ArrowUp' ? -1 : 1);
  }

  function onSearchKeydown(event: KeyboardEvent) {
    if (event.isComposing || event.key === 'Process') return;
    if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      dismiss(true);
    } else if (event.key === 'Tab') {
      dismiss(true);
    } else if (event.key === 'Enter') {
      event.preventDefault();
      if (active) choose(active);
    } else if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault();
      if (!results.items.length) return;
      const delta = event.key === 'ArrowDown' ? 1 : -1;
      activeIndex = (activeIndex + delta + results.items.length) % results.items.length;
      revealActive();
    }
  }

  function resetActive() {
    activeIndex = results.items.length ? 0 : -1;
    revealActive();
  }

  $effect(() => {
    if (!open) return;
    if (disabled) {
      dismiss();
      return;
    }
    function onOutside(event: PointerEvent) {
      if (event.target instanceof Node && !trigger.contains(event.target) && !popup.contains(event.target)) dismiss();
    }
    function onScroll(event: Event) {
      if (!(event.target instanceof Node) || !popup.contains(event.target)) positionPopup();
    }
    const viewport = window.visualViewport;
    document.addEventListener('pointerdown', onOutside);
    window.addEventListener('scroll', onScroll, true);
    window.addEventListener('resize', positionPopup);
    viewport?.addEventListener('resize', positionPopup);
    viewport?.addEventListener('scroll', positionPopup);
    return () => {
      document.removeEventListener('pointerdown', onOutside);
      window.removeEventListener('scroll', onScroll, true);
      window.removeEventListener('resize', positionPopup);
      viewport?.removeEventListener('resize', positionPopup);
      viewport?.removeEventListener('scroll', positionPopup);
    };
  });
</script>

{#snippet avatar(option: SearchableOption, monogram: boolean)}
  {#if option.avatarUrl || monogram}
    <span class="grid size-6 shrink-0 place-items-center overflow-hidden rounded-full bg-sunken text-[10px] font-semibold text-ink-2">
      {#if option.avatarUrl}
        <img src={option.avatarUrl} alt="" class="size-full object-cover" />
      {:else}
        {Array.from(option.label)[0]}
      {/if}
    </span>
  {/if}
{/snippet}

<button
  type="button"
  bind:this={trigger}
  aria-label={selected ? `${placeholder}，${selected.label}` : placeholder}
  aria-haspopup="listbox"
  aria-expanded={open}
  aria-controls={open ? `${id}-list` : undefined}
  {disabled}
  class="flex w-full min-w-0 items-center gap-2 border border-line bg-surface text-left text-xs text-ink shadow-xs transition hover:border-ink-3/40 focus-visible:outline-2 focus-visible:outline-ink-3 disabled:opacity-50 {shape === 'pill' ? 'rounded-full bg-raised' : 'rounded-xl'} {compact ? 'min-h-[38px] px-2.5' : 'min-h-10 px-3'}"
  onclick={() => open ? dismiss() : void show()}
  onkeydown={onTriggerKeydown}
>
  {#if selected}{@render avatar(selected, !compact)}{/if}
  <span class="min-w-0 flex-1 truncate {selected ? 'font-medium' : 'text-ink-3'}">{selected?.label ?? placeholder}</span>
  {#if selected?.badge && !compact}
    <span class="shrink-0 rounded-full bg-sunken px-1.5 py-0.5 text-[10px] text-ink-2">{selected.badge}</span>
  {/if}
  <ChevronDown size={13} class="shrink-0 text-ink-3 transition-transform {open ? 'rotate-180' : ''}" />
</button>

<div
  bind:this={popup}
  popover="manual"
  class="fixed inset-auto z-50 m-0 flex-col overflow-hidden rounded-xl border border-line bg-surface p-0 text-ink shadow-lg {open ? 'flex' : 'hidden'}"
>
  {#if open}
    <div class="sticky top-0 flex shrink-0 items-center gap-2 border-b border-line bg-surface px-3">
      <Search size={15} class="shrink-0 text-ink-3" />
      <input
        bind:this={searchInput}
        bind:value={query}
        oninput={() => void tick().then(resetActive)}
        onkeydown={onSearchKeydown}
        type="search"
        role="combobox"
        aria-label={searchPlaceholder}
        aria-controls={`${id}-list`}
        aria-expanded="true"
        aria-activedescendant={active ? `${id}-option-${activeIndex}` : undefined}
        aria-autocomplete="list"
        placeholder={searchPlaceholder}
        autocomplete="off"
        class="min-h-11 min-w-0 flex-1 text-sm outline-none pointer-coarse:text-[16px] placeholder:text-ink-3 [&::-webkit-search-cancel-button]:hidden"
      />
      {#if query}
        <button type="button" class="grid size-[38px] shrink-0 place-items-center rounded-lg text-ink-3 hover:bg-sunken" aria-label="清空搜索" tabindex="-1"
          onclick={() => { query = ''; resetActive(); searchInput?.focus(); }}><X size={14} /></button>
      {/if}
    </div>

    <div id={`${id}-list`} role="listbox" aria-label={placeholder} class="min-h-0 overflow-y-auto overscroll-contain p-1.5">
      {#each results.items as option, index (option.value)}
        <button
          id={`${id}-option-${index}`}
          type="button"
          role="option"
          aria-selected={option.value === value}
          tabindex="-1"
          onclick={() => choose(option)}
          class="flex min-h-[38px] w-full items-center gap-2 rounded-lg px-2 py-1.5 text-left text-xs {option.value === value ? 'bg-accent-soft text-accent-text' : index === activeIndex ? 'bg-sunken text-ink' : 'text-ink hover:bg-sunken'}"
        >
          {@render avatar(option, Boolean(option.avatarUrl))}
          <span class="min-w-0 flex-1">
            <span class="block truncate font-medium">{option.label}</span>
            {#if option.subtitle}<span class="block truncate text-[11px] text-ink-3">{option.subtitle}</span>{/if}
          </span>
          {#if option.badge}<span class="shrink-0 rounded-full bg-sunken px-1.5 py-0.5 text-[10px] text-ink-2">{option.badge}</span>{/if}
          {#if option.value === value}<Check size={14} class="shrink-0" />{/if}
        </button>
      {/each}
    </div>
    {#if results.remaining}
      <p class="shrink-0 border-t border-line bg-sunken px-3 py-2 text-[11px] text-ink-3" role="status">
        还有 {results.remaining} 项匹配，请继续输入缩小范围
      </p>
    {:else if !results.items.length}
      <p class="px-3 pb-3 text-center text-xs text-ink-3" role="status">{emptyText}</p>
    {/if}
    {#if footer}
      <div class="shrink-0 border-t border-line bg-sunken/50 p-1.5">
        {@render footer(dismiss)}
      </div>
    {/if}
  {/if}
</div>
