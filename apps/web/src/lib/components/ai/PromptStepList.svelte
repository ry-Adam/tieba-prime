<script lang="ts">
  import ArrowDown from 'lucide-svelte/icons/arrow-down';
  import ArrowUp from 'lucide-svelte/icons/arrow-up';
  import ChevronRight from 'lucide-svelte/icons/chevron-right';
  import Plus from 'lucide-svelte/icons/plus';
  import Sparkles from 'lucide-svelte/icons/sparkles';
  import Trash2 from 'lucide-svelte/icons/trash-2';
  import type { RpPromptStep } from '$lib/api/assistant-rp';
  import { uniqueKey } from '$lib/utils/dedupe';
  import { newId } from '$lib/utils/format';
  import Switch from '../ui/Switch.svelte';
  import { STEP_MARKER_META, stepMarkerBadge } from './rp-display';

  let {
    steps = $bindable<RpPromptStep[]>([]),
    disabled = false,
    addLabel = '添加条目',
    onchange,
  }: {
    steps: RpPromptStep[];
    disabled?: boolean;
    addLabel?: string;
    onchange?: (next: RpPromptStep[]) => void;
  } = $props();

  let openId = $state<string | null>(null);

  const hasRpBuilderStep = $derived(steps.some((s) => s.marker === 'rpBuilder'));
  const hasWebSearchStep = $derived(steps.some((s) => s.marker === 'webSearch'));

  const ROLES = [
    { value: 'system', label: 'system' },
    { value: 'user', label: 'user' },
    { value: 'assistant', label: 'assistant' },
  ] as const;

  function renumber(list: RpPromptStep[]): RpPromptStep[] {
    return list.map((s, order) => ({ ...s, order }));
  }

  function emit(next: RpPromptStep[]) {
    const ordered = renumber(next);
    steps = ordered;
    onchange?.(ordered);
  }

  function move(from: number, to: number) {
    if (disabled || to < 0 || to >= steps.length) return;
    const copy = [...steps];
    const [item] = copy.splice(from, 1);
    copy.splice(to, 0, item);
    emit(copy);
  }

  function toggleStep(id: string, enabled: boolean) {
    if (disabled) return;
    emit(steps.map((s) => (s.id === id ? { ...s, enabled } : s)));
  }

  function patchStep(id: string, patch: Partial<RpPromptStep>) {
    if (disabled) return;
    emit(steps.map((s) => (s.id === id ? { ...s, ...patch } : s)));
  }

  function removeStep(id: string) {
    if (disabled) return;
    emit(steps.filter((s) => s.id !== id));
    if (openId === id) openId = null;
  }

  function addStep() {
    if (disabled) return;
    const step: RpPromptStep = {
      id: newId(),
      name: '新条目',
      role: 'system',
      enabled: true,
      pinned_position: 'relative',
      content: '',
      order: steps.length,
      marker: null,
      injection_depth: 4,
      injection_order: 100,
    };
    emit([...steps, step]);
    openId = step.id;
  }

  function addRpBuilderStep() {
    if (disabled || hasRpBuilderStep) return;
    const step: RpPromptStep = {
      id: newId(),
      name: '角色卡工坊',
      role: 'system',
      enabled: true,
      pinned_position: 'relative',
      content: '',
      order: steps.length,
      marker: 'rpBuilder',
      injection_depth: 4,
      injection_order: 100,
    };
    emit([...steps, step]);
  }

  function addWebSearchStep() {
    if (disabled || hasWebSearchStep) return;
    const step: RpPromptStep = {
      id: newId(),
      name: '联网搜索',
      role: 'system',
      enabled: true,
      pinned_position: 'relative',
      content: '',
      order: steps.length,
      marker: 'webSearch',
      injection_depth: 4,
      injection_order: 100,
    };
    emit([...steps, step]);
  }
</script>

<div class="overflow-hidden rounded-xl border border-line bg-panel" data-testid="prompt-step-list">
  {#if steps.length === 0}
    <p class="px-3 py-4 text-center text-xs text-ink-3">暂无条目</p>
  {:else}
    <ol class="divide-y divide-line">
      {#each steps as step, i (uniqueKey(step.id, i))}
        {const open = $derived(openId === step.id)}
        {const markerMeta = $derived(step.marker ? STEP_MARKER_META[step.marker] ?? null : null)}
        {const markerBadge = $derived(
          step.marker === 'rpBuilder'
            ? STEP_MARKER_META.rpBuilder.shortBadge
            : step.marker === 'webSearch'
              ? STEP_MARKER_META.webSearch.shortBadge
              : stepMarkerBadge(step.marker),
        )}
        {const isAtDepth = $derived(step.pinned_position === 'at_depth')}
        {const depthNum = $derived(
          typeof step.injection_depth === 'number' && Number.isFinite(step.injection_depth)
            ? Math.max(0, Math.round(step.injection_depth))
            : 4,
        )}
        <li class="{step.enabled ? '' : 'bg-sunken/30'}">
          <div class="flex min-h-10 items-center gap-1 px-2 py-1">
            <div class="flex shrink-0 items-center">
              <button
                type="button"
                class="btn btn-quiet btn-icon size-6 text-ink-3 hover:text-ink disabled:opacity-30 max-md:size-8"
                aria-label="上移 {step.name}"
                title="上移"
                disabled={disabled || i === 0}
                onclick={() => move(i, i - 1)}
              ><ArrowUp size={12} /></button>
              <button
                type="button"
                class="btn btn-quiet btn-icon size-6 text-ink-3 hover:text-ink disabled:opacity-30 max-md:size-8"
                aria-label="下移 {step.name}"
                title="下移"
                disabled={disabled || i === steps.length - 1}
                onclick={() => move(i, i + 1)}
              ><ArrowDown size={12} /></button>
            </div>

            <button
              type="button"
              class="flex min-w-0 flex-1 items-center gap-1.5 py-1 text-left text-xs {step.enabled ? 'text-ink' : 'text-ink-3'}"
              aria-expanded={open}
              onclick={() => (openId = open ? null : step.id)}
            >
              <ChevronRight
                size={12}
                class="shrink-0 text-ink-3 transition-transform {open ? 'rotate-90' : ''}"
              />
              <span class="min-w-0 truncate font-medium">{step.name || '未命名条目'}</span>
              {#if markerBadge}
                <span
                  class="shrink-0 rounded-md bg-accent-soft px-1.5 py-0.5 text-[10px] font-medium text-accent-text whitespace-nowrap"
                  title={markerMeta?.description}
                >
                  {markerBadge}
                </span>
              {/if}
              {#if isAtDepth}
                <span class="shrink-0 rounded-md bg-warn-soft px-1.5 py-0.5 font-mono text-[10px] text-warn-text whitespace-nowrap">
                  📍 @D{depthNum}
                </span>
              {/if}
            </button>

            <div class="shrink-0 pl-1">
              <Switch
                checked={step.enabled}
                {disabled}
                label="启用 {step.name}"
                onchange={(on) => toggleStep(step.id, on)}
              />
            </div>
          </div>

          {#if open}
            <div class="space-y-2.5 border-t border-line bg-sunken/40 px-3 py-2.5">
              <div class="grid gap-2 sm:grid-cols-[1fr_110px]">
                <label class="block text-[11px] text-ink-2">
                  <span class="mb-1 block">标题</span>
                  <input
                    class="field h-8 px-2 text-xs"
                    value={step.name}
                    {disabled}
                    placeholder="条目标题"
                    oninput={(e) => patchStep(step.id, { name: e.currentTarget.value })}
                  />
                </label>
                <label class="block text-[11px] text-ink-2">
                  <span class="mb-1 block">角色</span>
                  <select
                    class="field h-8 px-2 text-xs"
                    value={step.role}
                    {disabled}
                    onchange={(e) => patchStep(step.id, { role: e.currentTarget.value })}
                  >
                    {#each ROLES as r (r.value)}
                      <option value={r.value}>{r.label}</option>
                    {/each}
                  </select>
                </label>
              </div>

              <div class="grid gap-2 sm:grid-cols-[1fr_110px]">
                <label class="block text-[11px] text-ink-2">
                  <span class="mb-1 block">位置</span>
                  <select
                    class="field h-8 px-2 text-xs"
                    value={isAtDepth ? 'at_depth' : 'relative'}
                    {disabled}
                    onchange={(e) => {
                      const mode = e.currentTarget.value;
                      patchStep(step.id, {
                        pinned_position: mode === 'at_depth' ? 'at_depth' : 'relative',
                        injection_depth: mode === 'at_depth' ? depthNum : step.injection_depth ?? 4,
                      });
                    }}
                  >
                    <option value="relative">相对位置</option>
                    <option value="at_depth">深度 @D</option>
                  </select>
                </label>
                {#if isAtDepth}
                  <label class="block text-[11px] text-ink-2">
                    <span class="mb-1 block">深度</span>
                    <input
                      type="number"
                      min="0"
                      max="99"
                      class="field h-8 px-2 text-xs tabular-nums"
                      value={depthNum}
                      {disabled}
                      onchange={(e) => {
                        const n = Number(e.currentTarget.value);
                        patchStep(step.id, {
                          injection_depth: Number.isFinite(n) ? Math.max(0, Math.min(99, Math.round(n))) : 0,
                        });
                      }}
                    />
                  </label>
                {/if}
              </div>

              {#if !step.marker}
                <label class="block text-[11px] text-ink-2">
                  <span class="mb-1 block">正文</span>
                  <textarea
                    class="field min-h-24 px-2.5 py-2 text-xs leading-relaxed"
                    rows="4"
                    value={step.content}
                    {disabled}
                    placeholder="填写这条提示词的内容"
                    oninput={(e) => patchStep(step.id, { content: e.currentTarget.value })}
                  ></textarea>
                </label>
                <div class="flex justify-end">
                  <button
                    type="button"
                    class="btn btn-quiet h-7 gap-1 px-2 text-xs text-danger-text"
                    {disabled}
                    onclick={() => removeStep(step.id)}
                  ><Trash2 size={12} />删除</button>
                </div>
              {:else}
                <div class="flex items-center justify-between gap-2 rounded-lg bg-panel px-2.5 py-1.5 text-[11px] text-ink-3">
                  <span>
                    {#if step.marker === 'tiebaTools'}
                      控制是否向模型开放贴吧查询与处置工具。
                    {:else if step.marker === 'tiebaContext'}
                      控制是否自动注入当前正在浏览的贴吧/帖子上下文。
                    {:else if step.marker === 'webSearch'}
                      {STEP_MARKER_META.webSearch.description}
                    {:else if step.marker === 'rpBuilder'}
                      {STEP_MARKER_META.rpBuilder.description}
                    {:else}
                      系统占位条目，运行时会自动填入对应内容。
                    {/if}
                  </span>
                  {#if step.marker === 'rpBuilder' || step.marker === 'webSearch'}
                    <button
                      type="button"
                      class="btn btn-quiet h-6 shrink-0 gap-1 px-1.5 text-[11px] text-danger-text"
                      {disabled}
                      onclick={() => removeStep(step.id)}
                    ><Trash2 size={11} />移除</button>
                  {/if}
                </div>
              {/if}
            </div>
          {/if}
        </li>
      {/each}
    </ol>
  {/if}

  <div class="flex divide-x divide-line border-t border-line">
    <button
      type="button"
      class="flex h-9 flex-1 items-center justify-center gap-1 text-xs font-medium text-ink-2 transition hover:bg-hover hover:text-ink disabled:opacity-50"
      {disabled}
      onclick={addStep}
    ><Plus size={13} />{addLabel}</button>
    {#if !hasWebSearchStep}
      <button
        type="button"
        class="flex h-9 shrink-0 items-center justify-center gap-1 px-3 text-xs font-medium text-accent-text transition hover:bg-accent-soft/50 disabled:opacity-50"
        title={STEP_MARKER_META.webSearch.description}
        {disabled}
        onclick={addWebSearchStep}
      >🌐 联网</button>
    {/if}
    {#if !hasRpBuilderStep}
      <button
        type="button"
        class="flex h-9 shrink-0 items-center justify-center gap-1 px-3 text-xs font-medium text-accent-text transition hover:bg-accent-soft/50 disabled:opacity-50"
        title={STEP_MARKER_META.rpBuilder.description}
        {disabled}
        onclick={addRpBuilderStep}
      ><Sparkles size={12} />角色工坊</button>
    {/if}
  </div>
</div>
