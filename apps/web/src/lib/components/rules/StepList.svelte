<script lang="ts">
  import ArrowDown from 'lucide-svelte/icons/arrow-down';
  import { uniqueKey } from '$lib/utils/dedupe';
  import ArrowUp from 'lucide-svelte/icons/arrow-up';
  import GripVertical from 'lucide-svelte/icons/grip-vertical';
  import ChevronRight from 'lucide-svelte/icons/chevron-right';
  import Plus from 'lucide-svelte/icons/plus';
  import Trash2 from 'lucide-svelte/icons/trash-2';
  import type { PromptStep } from '$lib/types';
  import type { RpPromptStep } from '$lib/api/assistant-rp';
  import { stepMarkerBadge } from '../ai/rp-display';
  import { moved, startReorder } from '$lib/utils/reorder';
  import Field from '../ui/Field.svelte';
  import Switch from '../ui/Switch.svelte';
  import { newStep } from './factory';

  let { steps = $bindable() }: { steps: PromptStep[] } = $props();
  let openId = $state<string | null>(null);
  let dragging = $state<string | null>(null);
  let listEl: HTMLElement;

  const POSITIONS = [
    { value: 'top', label: '最前面' },
    { value: 'before_context', label: '待判内容之前' },
    { value: 'after_context', label: '待判内容之后' },
    { value: 'bottom', label: '最后面' },
  ];
  const ROLES = [
    { value: 'system', label: '规则说明' },
    { value: 'user', label: '补充提问' },
    { value: 'assistant', label: '示范回答' },
  ];
  const positionLabel = (value: string) => POSITIONS.find((p) => p.value === value)?.label ?? value;

  const renumber = (list: PromptStep[]) => list.map((step, order) => ({ ...step, order }));
  function move(from: number, to: number) {
    if (to >= 0 && to < steps.length) steps = renumber(moved(steps, from, to));
  }
  function drag(event: PointerEvent, index: number, id: string) {
    startReorder(event, {
      container: listEl,
      item: ':scope > li',
      axis: 'y',
      index,
      onmove: move,
      // 展开的内容很高，拖动时先收起才好对位
      onactive: (on) => {
        dragging = on ? id : null;
        if (on) openId = null;
      },
    });
  }
  function add() {
    const step = newStep(steps.length);
    steps = [...steps, step];
    openId = step.id;
  }
</script>

<div class="overflow-hidden rounded-lg border border-line bg-panel">
  <ol bind:this={listEl}>
    {#each steps as step, i (uniqueKey(step.id, i))}
      {const open = $derived(openId === step.id)}
      {const rpStep = $derived(step as RpPromptStep)}
      {const markerBadge = $derived(stepMarkerBadge(rpStep.marker))}
      <li class="border-b border-line {dragging === step.id ? 'relative z-10 bg-accent-soft shadow-pop' : ''}">
        <div class="flex items-center gap-1 pr-2">
          <span
            class="flex h-7 w-6 shrink-0 cursor-grab touch-none items-center justify-center text-ink-3 hover:text-ink active:cursor-grabbing"
            role="presentation"
            title="按住拖动排序"
            onpointerdown={(e) => drag(e, i, step.id)}><GripVertical size={13} /></span
          >
          <button type="button" class="flex min-w-0 flex-1 items-center gap-1.5 py-1.5 text-left text-xs" aria-expanded={open} onclick={() => (openId = open ? null : step.id)}>
            <ChevronRight size={12} class="shrink-0 text-ink-3 transition-transform {open ? 'rotate-90' : ''}" />
            <span class="shrink-0 rounded-md bg-sunken px-1.5 py-0.5 text-[10px] text-ink-3">{ROLES.find((r) => r.value === step.role)?.label ?? '说明'}</span>
            <span class="truncate font-medium {step.enabled ? 'text-ink' : 'text-ink-3'}">{step.name || '未命名步骤'}</span>
            {#if markerBadge}
              <span class="shrink-0 rounded-md bg-accent-soft px-1.5 py-0.5 text-[10px] font-medium text-accent-text whitespace-nowrap">{markerBadge}</span>
            {/if}
            {#if step.pinned_position === 'at_depth'}
              <span class="shrink-0 rounded-md bg-warn-soft px-1.5 py-0.5 font-mono text-[10px] text-warn-text whitespace-nowrap">📍 @D{rpStep.injection_depth ?? 4}</span>
            {:else}
              <span class="shrink-0 text-[11px] text-ink-3 @max-md:hidden">{positionLabel(step.pinned_position)}</span>
            {/if}
          </button>
          <button type="button" class="btn btn-quiet btn-icon size-6" aria-label="上移 {step.name}" disabled={i === 0} onclick={() => move(i, i - 1)}><ArrowUp size={12} /></button>
          <button type="button" class="btn btn-quiet btn-icon size-6" aria-label="下移 {step.name}" disabled={i === steps.length - 1} onclick={() => move(i, i + 1)}><ArrowDown size={12} /></button>
          <Switch bind:checked={step.enabled} label="启用 {step.name}" />
        </div>
        {#if open}
          <div class="flex flex-col gap-2 bg-sunken px-3 py-2.5">
            <div class="grid gap-2 @lg:grid-cols-3">
              <Field label="步骤名称"><input class="field h-7 px-2 text-xs" bind:value={step.name} /></Field>
              <Field label="作用">
                <select class="field h-7 px-2 text-xs" bind:value={step.role}>{#each ROLES as r (r.value)}<option value={r.value}>{r.label}</option>{/each}</select>
              </Field>
              <Field label="放在哪里">
                <select class="field h-7 px-2 text-xs" bind:value={step.pinned_position}>{#each POSITIONS as p (p.value)}<option value={p.value}>{p.label}</option>{/each}</select>
              </Field>
            </div>
            <Field label="内容"><textarea class="field px-2 py-1.5 text-xs" rows="4" bind:value={step.content} placeholder="用自然的话告诉模型怎么判断"></textarea></Field>
            <button type="button" class="btn btn-quiet h-7 self-start px-2 text-xs text-danger-text" onclick={() => (steps = renumber(steps.filter((s) => s.id !== step.id)))}><Trash2 size={12} />删除步骤</button>
          </div>
        {/if}
      </li>
    {/each}
  </ol>
  <button type="button" class="flex h-7 w-full items-center gap-1.5 px-2.5 text-xs text-ink-2 hover:bg-hover" onclick={add}><Plus size={12} />添加判定步骤</button>
</div>
