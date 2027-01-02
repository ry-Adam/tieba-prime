<script lang="ts">
  import { tick } from 'svelte';
  import Check from 'lucide-svelte/icons/check';
  import ChevronDown from 'lucide-svelte/icons/chevron-down';
  import X from 'lucide-svelte/icons/x';
  import { ui } from '$lib/stores/ui.svelte';
  import { hidePopoverSafe, showPopoverSafe } from '$lib/utils/popover';

  export interface SelectOption<T extends string | number = string> {
    value: T;
    label: string;
    description?: string;
    disabled?: boolean;
    group?: string;
  }

  interface Props<T extends string | number = string> {
    value?: T;
    options: readonly SelectOption<T>[];
    placeholder?: string;
    title?: string;
    disabled?: boolean;
    id?: string;
    ariaLabel?: string;
    testId?: string;
    class?: string;
    menuClass?: string;
    onchange?: (value: T) => void;
  }

  let {
    value = $bindable<any>(''),
    options,
    placeholder = '请选择',
    title = '',
    disabled = false,
    id,
    ariaLabel,
    testId,
    class: className = '',
    menuClass = '',
    onchange,
  }: Props<any> = $props();

  const listboxId = $props.id();
  let open = $state(false);
  let triggerEl = $state<HTMLButtonElement | null>(null);
  let popEl = $state<HTMLDivElement | null>(null);
  let sheetEl = $state<HTMLDivElement | null>(null);
  let activeIndex = $state(-1);
  let popStyle = $state('');

  const selectedOption = $derived(
    options.find((opt) => opt.value === value || String(opt.value) === String(value)) ?? null,
  );
  const displayLabel = $derived(selectedOption?.label ?? placeholder);
  const isPlaceholder = $derived(!selectedOption);

  const groupedItems = $derived.by(() => {
    const out: Array<
      { kind: 'group'; label: string } | { kind: 'option'; option: SelectOption<any>; index: number }
    > = [];
    let lastGroup: string | undefined;
    options.forEach((option, index) => {
      if (option.group && option.group !== lastGroup) {
        out.push({ kind: 'group', label: option.group });
        lastGroup = option.group;
      }
      out.push({ kind: 'option', option, index });
    });
    return out;
  });

  function isSelected(opt: SelectOption<any>): boolean {
    return opt.value === value || String(opt.value) === String(value);
  }

  function positionPopover() {
    const trigger = triggerEl;
    if (!trigger) return;
    const rect = trigger.getBoundingClientRect();
    const vw = window.innerWidth;
    const vh = window.innerHeight;
    const gap = 6;
    const margin = 10;
    const spaceBelow = vh - rect.bottom - margin - gap;
    const spaceAbove = rect.top - margin - gap;
    const openUp = spaceBelow < 200 && spaceAbove > spaceBelow;
    const maxH = Math.max(140, Math.min(340, openUp ? spaceAbove : spaceBelow));
    const minW = Math.max(rect.width, 148);
    const maxW = Math.min(440, vw - margin * 2);
    const width = Math.min(Math.max(minW, rect.width), maxW);
    let left = rect.left;
    if (left + width > vw - margin) {
      left = Math.max(margin, vw - margin - width);
    }
    const topPos = openUp
      ? `bottom: ${Math.max(margin, vh - rect.top + gap)}px;`
      : `top: ${Math.min(vh - margin - 60, rect.bottom + gap)}px;`;
    popStyle = `left: ${left}px; ${topPos} min-width: ${minW}px; max-width: ${maxW}px; max-height: ${maxH}px;`;
  }

  function close(restoreFocus = false) {
    if (!open) return;
    open = false;
    hidePopoverSafe(popEl);
    hidePopoverSafe(sheetEl);
    if (restoreFocus) {
      void tick().then(() => triggerEl?.focus());
    }
  }

  async function openSelect() {
    if (disabled || !options.length) return;
    const selIdx = options.findIndex((o) => isSelected(o));
    activeIndex = selIdx >= 0 ? selIdx : options.findIndex((o) => !o.disabled);
    if (!ui.mobile) positionPopover();
    open = true;
    await tick();
    if (ui.mobile) {
      showPopoverSafe(sheetEl);
    } else {
      positionPopover();
      showPopoverSafe(popEl);
    }
    const container = ui.mobile ? sheetEl : popEl;
    const activeBtn = container?.querySelector<HTMLButtonElement>('[data-selected="true"]');
    activeBtn?.scrollIntoView({ block: 'nearest' });
  }

  function toggle() {
    if (open) close(false);
    else void openSelect();
  }

  function pick(option: SelectOption<any>) {
    if (option.disabled) return;
    const changed = option.value !== value;
    value = option.value;
    close(true);
    if (changed) onchange?.(option.value);
  }

  function moveActive(delta: number) {
    if (!options.length) return;
    let idx = activeIndex;
    for (let step = 0; step < options.length; step++) {
      idx = (idx + delta + options.length) % options.length;
      if (!options[idx]?.disabled) {
        activeIndex = idx;
        const container = ui.mobile ? sheetEl : popEl;
        container?.querySelector<HTMLElement>(`[data-opt-idx="${idx}"]`)?.scrollIntoView({ block: 'nearest' });
        return;
      }
    }
  }

  function onTriggerKeydown(e: KeyboardEvent) {
    if (disabled) return;
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp' || e.key === ' ' || e.key === 'Enter') {
      e.preventDefault();
      if (!open) {
        void openSelect();
      } else if (e.key === 'ArrowDown') {
        moveActive(1);
      } else if (e.key === 'ArrowUp') {
        moveActive(-1);
      } else if ((e.key === 'Enter' || e.key === ' ') && activeIndex >= 0 && options[activeIndex]) {
        pick(options[activeIndex]);
      }
    } else if (e.key === 'Escape' && open) {
      e.preventDefault();
      close(true);
    }
  }

  $effect(() => {
    if (!open) return;
    const releaseLayer = ui.pushLayer(`select:${listboxId}`, () => close(false));
    const onPointerDown = (e: PointerEvent) => {
      const target = e.target as Node | null;
      if (!target) return;
      if (triggerEl?.contains(target)) return;
      if (popEl?.contains(target)) return;
      if (sheetEl?.contains(target)) return;
      close(false);
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        close(true);
      } else if (e.key === 'ArrowDown') {
        e.preventDefault();
        moveActive(1);
      } else if (e.key === 'ArrowUp') {
        e.preventDefault();
        moveActive(-1);
      } else if (e.key === 'Enter' && activeIndex >= 0 && options[activeIndex]) {
        e.preventDefault();
        pick(options[activeIndex]);
      }
    };
    const onReposition = () => {
      if (!ui.mobile) positionPopover();
    };
    window.addEventListener('pointerdown', onPointerDown, true);
    window.addEventListener('keydown', onKeyDown, true);
    window.addEventListener('resize', onReposition);
    window.addEventListener('scroll', onReposition, true);
    return () => {
      releaseLayer();
      window.removeEventListener('pointerdown', onPointerDown, true);
      window.removeEventListener('keydown', onKeyDown, true);
      window.removeEventListener('resize', onReposition);
      window.removeEventListener('scroll', onReposition, true);
    };
  });
</script>

<button
  bind:this={triggerEl}
  {id}
  type="button"
  role="combobox"
  aria-controls={listboxId}
  aria-expanded={open}
  aria-haspopup="listbox"
  aria-label={ariaLabel || title || undefined}
  data-testid={testId}
  {disabled}
  class="field inline-flex items-center justify-between gap-2 text-left transition-colors select-none disabled:cursor-not-allowed disabled:opacity-50 {open
    ? 'border-accent ring-2 ring-accent/20'
    : 'hover:border-line-strong'} {className}"
  onclick={toggle}
  onkeydown={onTriggerKeydown}
>
  <span class="min-w-0 flex-1 truncate {isPlaceholder ? 'text-ink-3' : 'text-ink'}">
    {displayLabel}
  </span>
  <ChevronDown
    size={14}
    class="shrink-0 text-ink-3 transition-transform duration-150 {open ? 'rotate-180 text-accent-text' : ''}"
  />
</button>

{#if open}
  {#if ui.mobile}
    <!-- 移动端应用内精美底部选择弹窗（彻底替代丑陋的 Android 原生 select 弹窗） -->
    <div
      bind:this={sheetEl}
      popover="manual"
      role="presentation"
      class="fixed inset-0 m-0 flex size-full max-h-none max-w-none flex-col justify-end border-0 bg-black/45 p-0 backdrop-blur-[2px]"
      onpointerdown={(e) => {
        if (e.target === sheetEl) close(false);
      }}
    >
      <div
        class="flex max-h-[75dvh] w-full flex-col overflow-hidden rounded-t-2xl border-t border-line bg-raised shadow-2xl"
      >
        <div class="flex flex-col items-center pt-2 pb-1">
          <span class="h-1 w-9 rounded-full bg-line-strong"></span>
        </div>
        <div class="flex items-center justify-between gap-3 border-b border-line px-4 py-2.5">
          <span class="truncate text-[14px] font-semibold text-ink">
            {title || ariaLabel || '请选择'}
          </span>
          <button
            type="button"
            class="flex size-7 items-center justify-center rounded-full text-ink-3 hover:bg-hover hover:text-ink"
            aria-label="关闭"
            onclick={() => close(false)}
          >
            <X size={16} />
          </button>
        </div>
        <div
          id={listboxId}
          role="listbox"
          tabindex="-1"
          aria-label={title || ariaLabel || '选择选项'}
          class="overflow-y-auto px-2 py-2 pb-[max(0.75rem,env(safe-area-inset-bottom))]"
        >
          {#each groupedItems as item (item.kind === 'group' ? `g:${item.label}` : `o:${item.index}:${String(item.option.value)}`)}
            {#if item.kind === 'group'}
              <div class="px-3 pt-2.5 pb-1 text-[11px] font-semibold tracking-wide text-ink-3">
                {item.label}
              </div>
            {:else}
              <button
                type="button"
                role="option"
                aria-selected={isSelected(item.option)}
                data-selected={isSelected(item.option)}
                data-opt-idx={item.index}
                disabled={item.option.disabled}
                class="flex w-full items-center justify-between gap-3 rounded-xl px-3.5 py-3 text-left transition-colors disabled:cursor-not-allowed disabled:opacity-40 {isSelected(item.option)
                  ? 'bg-accent-soft/80 text-accent-text'
                  : 'text-ink active:bg-hover'}"
                onclick={() => pick(item.option)}
              >
                <div class="min-w-0 flex-1">
                  <div class="text-[14px] leading-snug {isSelected(item.option) ? 'font-semibold' : 'font-normal'} break-words">
                    {item.option.label}
                  </div>
                  {#if item.option.description}
                    <div class="mt-0.5 text-[12px] leading-snug text-ink-3 break-words">
                      {item.option.description}
                    </div>
                  {/if}
                </div>
                <span
                  class="flex size-5 shrink-0 items-center justify-center rounded-full border transition-colors {isSelected(item.option)
                    ? 'border-accent bg-accent text-white'
                    : 'border-line-strong bg-transparent'}"
                >
                  {#if isSelected(item.option)}<Check size={12} strokeWidth={3} />{/if}
                </span>
              </button>
            {/if}
          {/each}
        </div>
      </div>
    </div>
  {:else}
    <!-- 桌面端顶层自适应精致弹出面板 -->
    <div
      bind:this={popEl}
      id={listboxId}
      popover="manual"
      role="listbox"
      tabindex="-1"
      aria-label={title || ariaLabel || '选择选项'}
      style={popStyle}
      class="fixed m-0 overflow-y-auto rounded-xl border border-line bg-raised p-1.5 shadow-pop {menuClass}"
    >
      {#each groupedItems as item (item.kind === 'group' ? `g:${item.label}` : `o:${item.index}:${String(item.option.value)}`)}
        {#if item.kind === 'group'}
          <div class="px-2.5 pt-2 pb-1 text-[10.5px] font-semibold tracking-wide text-ink-3">
            {item.label}
          </div>
        {:else}
          <button
            type="button"
            role="option"
            aria-selected={isSelected(item.option)}
            data-selected={isSelected(item.option)}
            data-opt-idx={item.index}
            disabled={item.option.disabled}
            class="flex w-full items-center justify-between gap-2.5 rounded-lg px-2.5 py-2 text-left text-[13px] transition-colors disabled:cursor-not-allowed disabled:opacity-40 {isSelected(item.option)
              ? 'bg-accent-soft/80 font-medium text-accent-text'
              : item.index === activeIndex
                ? 'bg-hover text-ink'
                : 'text-ink hover:bg-hover'}"
            onmouseenter={() => (activeIndex = item.index)}
            onclick={() => pick(item.option)}
          >
            <div class="min-w-0 flex-1">
              <div class="leading-snug break-words">{item.option.label}</div>
              {#if item.option.description}
                <div class="mt-0.5 text-[11px] leading-snug text-ink-3 break-words">
                  {item.option.description}
                </div>
              {/if}
            </div>
            {#if isSelected(item.option)}
              <Check size={14} class="shrink-0 text-accent-text" />
            {/if}
          </button>
        {/if}
      {/each}
    </div>
  {/if}
{/if}
