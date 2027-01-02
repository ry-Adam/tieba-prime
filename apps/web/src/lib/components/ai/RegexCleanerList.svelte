<script lang="ts">
  import Select from '$lib/components/ui/Select.svelte';
  import ChevronRight from 'lucide-svelte/icons/chevron-right';
  import Plus from 'lucide-svelte/icons/plus';
  import Trash2 from 'lucide-svelte/icons/trash-2';
  import type { RpTextCleaner, RpTextCleanerStage } from '$lib/api/assistant-rp';
  import { uniqueKey } from '$lib/utils/dedupe';
  import { newId } from '$lib/utils/format';
  import Switch from '../ui/Switch.svelte';
  import { formatCleanerStage, RP_CLEANER_STAGES } from './rp-display';

  let {
    cleaners = [],
    busy = false,
    defaultStage = 'ai_display' as RpTextCleanerStage,
    presetId = null as string | null,
    onSave,
    onDelete,
  }: {
    cleaners: RpTextCleaner[];
    busy?: boolean;
    defaultStage?: RpTextCleanerStage;
    presetId?: string | null;
    onSave: (cleaner: RpTextCleaner) => Promise<boolean | void> | void;
    onDelete: (id: string) => Promise<boolean | void> | void;
  } = $props();

  let openId = $state<string | null>(null);
  let draft = $state<RpTextCleaner | null>(null);

  const stageTone = (stage: string) => {
    if (stage === 'ai_display') return 'bg-accent-soft text-accent-text';
    if (stage === 'prompt_only') return 'bg-warn-soft text-warn-text';
    if (stage === 'user_input') return 'bg-ok-soft text-ok-text';
    return 'bg-sunken text-ink-2';
  };

  function toggleRow(item: RpTextCleaner) {
    if (openId === item.id) {
      openId = null;
      draft = null;
      return;
    }
    openId = item.id;
    draft = { ...item };
  }

  function addNew() {
    const id = newId();
    const fresh: RpTextCleaner = {
      id,
      name: '',
      enabled: true,
      stage: defaultStage,
      pattern: '',
      replacement: '',
      is_regex: true,
      order: cleaners.length,
      trim_strings: [],
      pack_id: null,
      min_depth: null,
      max_depth: null,
      preset_id: presetId,
    };
    openId = id;
    draft = fresh;
  }

  async function submit() {
    if (!draft || !draft.name.trim() || !draft.pattern) return;
    const res = await onSave({
      ...draft,
      name: draft.name.trim(),
    });
    if (res !== false) {
      openId = null;
      draft = null;
    }
  }
</script>

<div class="overflow-hidden rounded-xl border border-line bg-panel" data-testid="regex-cleaner-list">
  {#if draft && !cleaners.some((c) => c.id === draft?.id)}
    <div class="border-b border-line bg-sunken/35 px-3 py-2.5">
      {@render cleanerEditor(draft, false)}
    </div>
  {/if}

  {#if cleaners.length === 0 && !draft}
    <p class="px-3 py-4 text-center text-xs text-ink-3">暂无正则脚本</p>
  {:else}
    <ul class="divide-y divide-line">
      {#each cleaners as item, i (uniqueKey(item.id, i))}
        {const open = $derived(openId === item.id && draft !== null)}
        <li class="{item.enabled ? '' : 'bg-sunken/30'}">
          <div class="flex min-h-10 items-center gap-2 px-2.5 py-1.5">
            <span class="shrink-0 rounded-md px-1.5 py-0.5 text-[10px] font-medium whitespace-nowrap {stageTone(item.stage)}">
              {formatCleanerStage(item.stage)}
            </span>
            <button
              type="button"
              class="flex min-w-0 flex-1 items-center gap-1.5 text-left text-xs"
              aria-expanded={open}
              onclick={() => toggleRow(item)}
            >
              <ChevronRight
                size={12}
                class="shrink-0 text-ink-3 transition-transform {open ? 'rotate-90' : ''}"
              />
              <span class="min-w-0 truncate font-medium {item.enabled ? 'text-ink' : 'text-ink-3'}">{item.name || '未命名规则'}</span>
            </button>
            <Switch
              checked={item.enabled}
              disabled={busy}
              label="启用 {item.name}"
              onchange={(enabled) => void onSave({ ...$state.snapshot(item), enabled })}
            />
          </div>

          {#if open && draft}
            <div class="border-t border-line bg-sunken/35 px-3 py-2.5">
              {@render cleanerEditor(draft, true)}
            </div>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}

  <button
    type="button"
    class="flex h-9 w-full items-center justify-center gap-1 border-t border-line text-xs font-medium text-ink-2 transition hover:bg-hover hover:text-ink disabled:opacity-50"
    disabled={busy}
    onclick={addNew}
  ><Plus size={13} />添加规则</button>
</div>

{#snippet cleanerEditor(item: RpTextCleaner, isExisting: boolean)}
  <div class="space-y-2.5">
    <div class="grid gap-2 sm:grid-cols-[1fr_116px]">
      <label class="block text-[11px] text-ink-2">
        <span class="mb-1 block">名称</span>
        <input class="field h-8 px-2 text-xs" bind:value={item.name} placeholder="规则名称" />
      </label>
      <label class="block text-[11px] text-ink-2">
        <span class="mb-1 block">作用阶段</span>
        <Select
          class="h-8 w-full px-2 text-xs"
          title="作用阶段"
          bind:value={item.stage}
          options={RP_CLEANER_STAGES}
        />
      </label>
    </div>

    <label class="block text-[11px] text-ink-2">
      <span class="mb-1 block">查找规则</span>
      <input class="field h-8 px-2 font-mono text-xs" bind:value={item.pattern} spellcheck="false" placeholder="正则或文本" />
    </label>

    <label class="block text-[11px] text-ink-2">
      <span class="mb-1 block">替换为</span>
      <input class="field h-8 px-2 font-mono text-xs" bind:value={item.replacement} spellcheck="false" placeholder="留空表示删除" />
    </label>

    <div class="flex flex-wrap items-center gap-3 text-[11px] text-ink-2">
      <label class="flex items-center gap-1.5">
        <input type="checkbox" bind:checked={item.is_regex} />正则开关
      </label>
      <label class="flex items-center gap-1">
        <span>最小深度</span>
        <input
          type="number"
          min="0"
          class="field h-7 w-14 px-1.5 text-center text-xs tabular-nums"
          value={item.min_depth ?? ''}
          placeholder="-"
          oninput={(e) => {
            const v = e.currentTarget.value.trim();
            item.min_depth = v === '' ? null : Math.max(0, Math.round(Number(v)));
          }}
        />
      </label>
      <label class="flex items-center gap-1">
        <span>最大深度</span>
        <input
          type="number"
          min="0"
          class="field h-7 w-14 px-1.5 text-center text-xs tabular-nums"
          value={item.max_depth ?? ''}
          placeholder="-"
          oninput={(e) => {
            const v = e.currentTarget.value.trim();
            item.max_depth = v === '' ? null : Math.max(0, Math.round(Number(v)));
          }}
        />
      </label>
    </div>

    <div class="flex flex-wrap items-center gap-2">
      {#if isExisting}
        <button
          type="button"
          class="btn btn-quiet mr-auto h-7 gap-1 px-2 text-xs text-danger-text"
          disabled={busy}
          onclick={async () => {
            await onDelete(item.id);
            openId = null;
            draft = null;
          }}
        ><Trash2 size={12} />删除</button>
      {/if}
      <button
        type="button"
        class="btn btn-quiet h-7 px-2.5 text-xs"
        disabled={busy}
        onclick={() => {
          openId = null;
          draft = null;
        }}
      >取消</button>
      <button
        type="button"
        class="btn btn-primary h-7 px-3 text-xs"
        disabled={busy || !item.name.trim() || !item.pattern}
        onclick={() => void submit()}
      >保存</button>
    </div>
  </div>
{/snippet}
