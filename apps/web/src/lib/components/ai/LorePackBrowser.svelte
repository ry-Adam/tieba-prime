<script lang="ts">
  import Select from '$lib/components/ui/Select.svelte';
  import ChevronLeft from 'lucide-svelte/icons/chevron-left';
  import ChevronRight from 'lucide-svelte/icons/chevron-right';
  import Download from 'lucide-svelte/icons/download';
  import MoreHorizontal from 'lucide-svelte/icons/more-horizontal';
  import Plus from 'lucide-svelte/icons/plus';
  import Search from 'lucide-svelte/icons/search';
  import Trash2 from 'lucide-svelte/icons/trash-2';
  import Upload from 'lucide-svelte/icons/upload';
  import { openMenu } from '../ui/Menu.svelte';
  import type {
    LoreFuzzyMode,
    RpLoreEntry,
    RpLorePackSummary,
    RpLorePosition,
    RpLoreSecondaryLogic,
  } from '$lib/api/assistant-rp';
  import { uniqueKey } from '$lib/utils/dedupe';
  import { newId, splitList } from '$lib/utils/format';
  import Switch from '../ui/Switch.svelte';
  import SearchableSelect from './SearchableSelect.svelte';
  import {
    filterLoreEntries,
    formatLorePosition,
    formatSecondaryLogic,
    fuzzyModeLabel,
    paginateLoreEntries,
    type LoreLampFilter,
  } from './rp-display';

  const PAGE_SIZE = 30;
  const UNGROUPED_ID = '__ungrouped__';
  const DEFAULT_FUZZY_MODE: LoreFuzzyMode = 'off';
  const DEFAULT_FUZZY_TOP_K = 2;
  const DEFAULT_FUZZY_THRESHOLD = 0.35;
  const FUZZY_MODES: readonly LoreFuzzyMode[] = ['off', 'local_bm25', 'hybrid_llm'];

  let {
    packs = [],
    entries = [],
    selectedPackId = $bindable<string | null>(null),
    mountedPackIds = [],
    showMountCheckboxes = false,
    busy = false,
    onToggleMountPack,
    onCreatePack,
    onUpdatePack,
    onImportPack,
    onExportPack,
    onDeletePack,
    onSaveEntry,
    onDeleteEntry,
  }: {
    packs: RpLorePackSummary[];
    entries: RpLoreEntry[];
    selectedPackId?: string | null;
    mountedPackIds?: string[];
    showMountCheckboxes?: boolean;
    busy?: boolean;
    onToggleMountPack?: (packId: string, mounted: boolean) => void;
    onCreatePack?: (name: string) => Promise<void> | void;
    onUpdatePack?: (packId: string, patch: Partial<RpLorePackSummary>) => Promise<boolean | void> | void;
    onImportPack?: (file: File) => Promise<void> | void;
    onExportPack?: (packId: string) => Promise<void> | void;
    onDeletePack?: (packId: string) => Promise<void> | void;
    onSaveEntry: (entry: RpLoreEntry) => Promise<boolean | void> | void;
    onDeleteEntry: (id: string) => Promise<boolean | void> | void;
  } = $props();

  let fileInputEl = $state<HTMLInputElement>();
  let creatingPack = $state(false);
  let newPackName = $state('');
  let search = $state('');
  let lampFilter = $state<LoreLampFilter>('all');
  let currentPage = $state(1);
  let openEntryId = $state<string | null>(null);
  let draft = $state<RpLoreEntry | null>(null);
  let primaryKwText = $state('');
  let secondaryKwText = $state('');
  let fuzzyTopKInput = $state<number | undefined>(DEFAULT_FUZZY_TOP_K);
  let fuzzyThresholdInput = $state<number | undefined>(DEFAULT_FUZZY_THRESHOLD);

  const packOptions = $derived.by(() => {
    const options = packs.map((pack) => ({
      value: pack.id,
      label: pack.name,
      subtitle: pack.description,
      badge: `${pack.entry_count} 条`,
    }));
    if (!packs.some((pack) => pack.id === UNGROUPED_ID)) {
      const ungroupedCount = entries.filter((entry) => !entry.pack_id).length;
      if (ungroupedCount) options.push({ value: UNGROUPED_ID, label: '未分组词条', subtitle: undefined, badge: `${ungroupedCount} 条` });
    }
    return options;
  });

  $effect(() => {
    if (!packOptions.some((option) => option.value === selectedPackId)) {
      selectedPackId = packOptions[0]?.value ?? null;
    }
  });

  $effect(() => {
    void selectedPackId;
    openEntryId = null;
    draft = null;
  });

  const activePack = $derived(packs.find((pack) => pack.id === selectedPackId));
  const activeFuzzyMode = $derived<LoreFuzzyMode>(activePack?.fuzzy_mode ?? DEFAULT_FUZZY_MODE);

  $effect(() => {
    fuzzyTopKInput = activePack?.fuzzy_top_k ?? DEFAULT_FUZZY_TOP_K;
    fuzzyThresholdInput = activePack?.fuzzy_threshold ?? DEFAULT_FUZZY_THRESHOLD;
  });

  // 切换世界书、搜索词或灯色筛选时自动回到第 1 页
  let prevFilterKey = '';
  $effect(() => {
    const key = `${selectedPackId ?? ''}\0${lampFilter}\0${search}`;
    if (prevFilterKey && key !== prevFilterKey) {
      currentPage = 1;
    }
    prevFilterKey = key;
  });

  // 先按包过滤并排序一次，避免输入搜索词时对上千条重复排序
  const packEntries = $derived.by(() => {
    const scoped: RpLoreEntry[] = [];
    for (let i = 0; i < entries.length; i += 1) {
      const e = entries[i];
      if (selectedPackId === UNGROUPED_ID) {
        if (e.pack_id) continue;
      } else if (selectedPackId) {
        if (e.pack_id !== selectedPackId) continue;
      }
      scoped.push(e);
    }
    scoped.sort((a, b) => (a.order ?? a.priority) - (b.order ?? b.priority));
    return scoped;
  });

  const lampCounts = $derived.by(() => {
    let constant = 0;
    let selective = 0;
    let disabled = 0;
    for (let i = 0; i < packEntries.length; i += 1) {
      const e = packEntries[i];
      if (!e.enabled) {
        disabled += 1;
      } else if (e.always_active) {
        constant += 1;
      } else {
        selective += 1;
      }
    }
    return { all: packEntries.length, constant, selective, disabled };
  });

  const filteredEntries = $derived(filterLoreEntries(packEntries, search, lampFilter));
  const pagedEntries = $derived(paginateLoreEntries(filteredEntries, currentPage, PAGE_SIZE));
  const visibleEntries = $derived(pagedEntries.items);
  const isCreatingNewDraft = $derived(Boolean(draft && !packEntries.some((e) => e.id === draft?.id)));

  async function savePackFuzzyPatch(patch: Partial<RpLorePackSummary>) {
    if (!activePack || !onUpdatePack) return;
    return onUpdatePack(activePack.id, patch);
  }

  async function commitFuzzyTopK() {
    const next = Math.max(1, Math.min(5, Math.round(fuzzyTopKInput ?? DEFAULT_FUZZY_TOP_K)));
    fuzzyTopKInput = next;
    if (next !== (activePack?.fuzzy_top_k ?? DEFAULT_FUZZY_TOP_K)) {
      const id = activePack?.id;
      if (await savePackFuzzyPatch({ fuzzy_top_k: next }) === false && activePack?.id === id) {
        fuzzyTopKInput = activePack?.fuzzy_top_k ?? DEFAULT_FUZZY_TOP_K;
      }
    }
  }

  async function commitFuzzyThreshold() {
    const next = Math.round(Math.max(0.10, Math.min(0.95, fuzzyThresholdInput ?? DEFAULT_FUZZY_THRESHOLD)) * 100) / 100;
    fuzzyThresholdInput = next;
    if (next !== (activePack?.fuzzy_threshold ?? DEFAULT_FUZZY_THRESHOLD)) {
      const id = activePack?.id;
      if (await savePackFuzzyPatch({ fuzzy_threshold: next }) === false && activePack?.id === id) {
        fuzzyThresholdInput = activePack?.fuzzy_threshold ?? DEFAULT_FUZZY_THRESHOLD;
      }
    }
  }

  function keywordsFrom(text: string, regex: boolean) {
    return regex ? text.split('\n').map((line) => line.trim()).filter(Boolean) : splitList(text);
  }

  function setRegex(item: RpLoreEntry, regex: boolean) {
    const separator = regex ? '\n' : ', ';
    primaryKwText = keywordsFrom(primaryKwText, item.is_regex).join(separator);
    secondaryKwText = keywordsFrom(secondaryKwText, item.is_regex).join(separator);
    item.is_regex = regex;
  }

  function normalizeTurns(value?: number) {
    return Math.min(0xffffffff, Math.max(0, Math.round(value ?? 0)));
  }

  function openEditor(entry: RpLoreEntry) {
    if (openEntryId === entry.id) {
      openEntryId = null;
      draft = null;
      return;
    }
    openEntryId = entry.id;
    draft = {
      ...entry,
      primary_keywords: [...entry.primary_keywords],
      secondary_keywords: [...entry.secondary_keywords],
      positive_examples: [...entry.positive_examples],
      negative_examples: [...entry.negative_examples],
      position: entry.position || 'before_char',
      role: entry.role ?? 'system',
      depth: typeof entry.depth === 'number' ? entry.depth : 4,
      case_sensitive: Boolean(entry.case_sensitive),
      match_whole_words: Boolean(entry.match_whole_words ?? entry.whole_word),
      whole_word: undefined,
      probability: typeof entry.probability === 'number' ? entry.probability : 100,
    };
    const separator = entry.is_regex ? '\n' : ', ';
    primaryKwText = entry.primary_keywords.join(separator);
    secondaryKwText = entry.secondary_keywords.join(separator);
  }

  function createNewEntry() {
    const id = newId();
    const fresh: RpLoreEntry = {
      id,
      title: '',
      category: '世界书',
      enabled: true,
      always_active: false,
      primary_keywords: [],
      secondary_keywords: [],
      secondary_logic: 'and_any',
      is_regex: false,
      priority: 100,
      content: '',
      shared_with_assistant: true,
      updated_at: new Date().toISOString(),
      scope: 'global',
      fid: null,
      pack_id: selectedPackId && selectedPackId !== UNGROUPED_ID ? selectedPackId : null,
      builtin_version: 0,
      user_modified: true,
      shared_with_analysis: false,
      positive_examples: [],
      negative_examples: [],
      position: 'before_char',
      depth: 4,
      role: 'system',
      case_sensitive: false,
      match_whole_words: false,
      sticky: 0,
      cooldown: 0,
      delay: 0,
      exclude_recursion: false,
      prevent_recursion: false,
      probability: 100,
    };
    openEntryId = id;
    draft = fresh;
    primaryKwText = '';
    secondaryKwText = '';
  }

  async function submitDraft() {
    if (!draft || !draft.title.trim()) return;
    const payload: RpLoreEntry = {
      ...draft,
      title: draft.title.trim(),
      primary_keywords: keywordsFrom(primaryKwText, draft.is_regex),
      secondary_keywords: keywordsFrom(secondaryKwText, draft.is_regex),
      sticky: normalizeTurns(draft.sticky),
      cooldown: normalizeTurns(draft.cooldown),
      delay: normalizeTurns(draft.delay),
      position: draft.position || 'before_char',
      depth:
        draft.position === 'at_depth'
          ? Math.max(0, Math.min(99, Math.round(Number(draft.depth ?? 4))))
          : Number(draft.depth ?? 4),
      probability: Math.max(0, Math.min(100, Math.round(Number(draft.probability ?? 100)))),
      priority: Math.round(Number(draft.priority ?? 100)),
      user_modified: true,
      updated_at: new Date().toISOString(),
    };
    const res = await onSaveEntry(payload);
    if (res !== false) {
      openEntryId = null;
      draft = null;
    }
  }

  async function submitNewPack() {
    const trimmed = newPackName.trim();
    if (!trimmed || !onCreatePack) return;
    await onCreatePack(trimmed);
    newPackName = '';
    creatingPack = false;
  }

  async function handleFilePick(e: Event) {
    const el = e.currentTarget as HTMLInputElement;
    const file = el.files?.[0];
    el.value = '';
    if (!file || !onImportPack) return;
    await onImportPack(file);
  }
  function openPackActions(e: MouseEvent) {
    if (!selectedPackId) return;
    const packId = selectedPackId;
    const pack = activePack;
    const items = [];
    if (onExportPack) {
      items.push({
        label: '导出世界书 JSON',
        icon: Download,
        disabled: busy,
        run: () => void onExportPack(packId),
      });
    }
    if (onDeletePack) {
      items.push({
        label: '删除此世界书',
        hint: pack?.is_builtin ? '内置不可删' : undefined,
        icon: Trash2,
        danger: true,
        separated: items.length > 0,
        disabled: busy || !pack || pack.is_builtin,
        run: () => {
          if (pack) void onDeletePack(pack.id);
        },
      });
    }
    if (items.length === 0) return;
    openMenu(e, items, { header: pack?.name || '世界书操作' });
  }
</script>

<div class="space-y-3" data-testid="lore-pack-browser">
  <input
    bind:this={fileInputEl}
    type="file"
    accept="*/*"
    class="sr-only"
    onchange={handleFilePick}
  />

  <!-- 顶部集合栏：切换 / 新建 / 导入（与角色卡、预设完全统一） -->
  <div class="flex items-center gap-1.5">
    <div class="min-w-0 flex-1">
      <SearchableSelect
        options={packOptions}
        value={selectedPackId ?? ''}
        placeholder="选择世界书"
        searchPlaceholder="搜索世界书…"
        emptyText="暂无世界书"
        onchange={(id) => (selectedPackId = id)}
      />
    </div>
    {#if onCreatePack}
      <button
        type="button"
        class="btn h-10 shrink-0 gap-1 rounded-xl px-2.5 text-xs font-medium"
        disabled={busy}
        onclick={() => (creatingPack = !creatingPack)}
      ><Plus size={14} />新建</button>
    {/if}
    {#if onImportPack}
      <button
        type="button"
        class="btn h-10 shrink-0 gap-1 rounded-xl border-accent/30 bg-accent-soft/75 px-2.5 text-xs font-medium text-accent-text hover:bg-accent-soft"
        disabled={busy}
        onclick={() => fileInputEl?.click()}
      ><Upload size={14} />导入</button>
    {/if}
  </div>

  {#if creatingPack}
    <form
      class="flex items-center gap-1.5 rounded-2xl border border-line bg-surface p-2.5"
      onsubmit={(e) => {
        e.preventDefault();
        void submitNewPack();
      }}
    >
      <input
        class="field h-8 min-w-0 flex-1 rounded-xl px-2.5 text-xs"
        bind:value={newPackName}
        placeholder="输入世界书名称"
      />
      <button type="submit" class="btn btn-primary h-8 rounded-xl px-3 text-xs" disabled={busy || !newPackName.trim()}>创建</button>
      <button type="button" class="btn btn-quiet h-8 rounded-xl px-2 text-xs" onclick={() => (creatingPack = false)}>取消</button>
    </form>
  {/if}

  <section class="overflow-hidden rounded-2xl border border-line bg-surface">
    {#if activePack}
      <div class="flex items-center justify-between gap-2 border-b border-line/70 px-3.5 py-2">
        <div class="flex min-w-0 items-center gap-1.5">
          <span class="truncate text-xs font-semibold text-ink">{activePack.name}</span>
          <span class="shrink-0 rounded-full bg-sunken px-2 py-0.5 text-[11px] font-medium text-ink-2 tabular-nums">{packEntries.length} 条</span>
          {#if activePack.is_builtin}
            <span class="shrink-0 rounded-full bg-sunken px-2 py-0.5 text-[11px] text-ink-3">内置</span>
          {/if}
        </div>
        {#if onExportPack || onDeletePack}
          <button
            type="button"
            class="btn btn-quiet h-8 w-8 shrink-0 rounded-lg p-0 text-ink-2 hover:text-ink"
            aria-label="世界书更多操作"
            title="导出与删除"
            disabled={busy || !selectedPackId}
            onclick={openPackActions}
          ><MoreHorizontal size={16} /></button>
        {/if}
      </div>
    {/if}

    {#if selectedPackId && showMountCheckboxes && onToggleMountPack}
      <div class="flex items-center justify-between gap-2 border-b border-line px-3.5 py-2 text-xs text-ink-2">
        <span>挂载到当前对话</span>
        <Switch label="挂载到当前对话" checked={mountedPackIds.includes(selectedPackId)} disabled={busy}
          onchange={(mounted) => selectedPackId && onToggleMountPack(selectedPackId, mounted)} />
      </div>
    {/if}

    {#if activePack && onUpdatePack}
      <div class="flex flex-wrap items-center gap-1.5 border-b border-line bg-sunken/35 px-3 py-2" data-testid="lore-pack-fuzzy-settings">
        <div class="flex flex-wrap items-center gap-1.5">
          <span class="shrink-0 text-[11px] font-medium text-ink-2">🟣 模糊触发</span>
          <div class="inline-flex rounded-lg border border-line bg-surface p-0.5 text-[11px]" role="group" aria-label="模糊触发模式">
            {#each FUZZY_MODES as mode (mode)}
              <button
                type="button"
                class="min-h-8 rounded-md px-1 font-medium whitespace-nowrap transition {activeFuzzyMode === mode
                  ? 'bg-accent-soft text-accent-text'
                  : 'text-ink-3 hover:text-ink'}"
                aria-pressed={activeFuzzyMode === mode}
                disabled={busy}
                onclick={() => {
                  if (activeFuzzyMode === mode) return;
                  void savePackFuzzyPatch({
                    fuzzy_mode: mode,
                    fuzzy_top_k: activePack.fuzzy_top_k ?? DEFAULT_FUZZY_TOP_K,
                    fuzzy_threshold: activePack.fuzzy_threshold ?? DEFAULT_FUZZY_THRESHOLD,
                  });
                }}
              >{fuzzyModeLabel(mode)}</button>
            {/each}
          </div>
        </div>
        <div class="flex items-center gap-1.5 text-[11px] text-ink-2">
          <label class="flex items-center gap-0.5 whitespace-nowrap">
            <span>Top-K</span>
            <input type="number" min="1" max="5" step="1" class="field h-8 w-9 px-1 text-xs tabular-nums"
              aria-label="模糊触发 Top-K" disabled={busy || activeFuzzyMode === 'off'}
              bind:value={fuzzyTopKInput} onchange={() => void commitFuzzyTopK()} />
          </label>
          <label class="flex items-center gap-0.5 whitespace-nowrap">
            <span>阈值</span>
            <input type="number" min="0.10" max="0.95" step="0.01" class="field h-8 w-12 px-1 text-xs tabular-nums"
              aria-label="模糊触发阈值" disabled={busy || activeFuzzyMode === 'off'}
              bind:value={fuzzyThresholdInput} onchange={() => void commitFuzzyThreshold()} />
          </label>
        </div>
      </div>
    {/if}
  </section>

  <!-- 词条列表 -->
  <section class="overflow-hidden rounded-xl border border-line bg-surface">
    <div class="space-y-2 border-b border-line px-2.5 py-2">
      <div class="flex flex-wrap items-center gap-1.5">
        <div class="relative min-w-[140px] flex-1">
          <Search size={12} class="pointer-events-none absolute top-1/2 left-2 -translate-y-1/2 text-ink-3" />
          <input
            class="field h-7 w-full pr-2 pl-6 text-xs"
            bind:value={search}
            placeholder="搜索标题、关键词或正文…"
            aria-label="搜索世界书词条"
          />
        </div>
        <button
          type="button"
          class="btn btn-primary h-7 gap-1 px-2 text-xs"
          aria-label="新建条目"
          disabled={busy}
          onclick={createNewEntry}
        ><Plus size={12} />新建</button>
      </div>

      <div class="flex flex-wrap items-center gap-1" role="tablist" aria-label="词条状态筛选">
        <button
          type="button"
          role="tab"
          aria-selected={lampFilter === 'all'}
          class="rounded-full px-2 py-0.5 text-[11px] font-medium whitespace-nowrap tabular-nums transition {lampFilter === 'all'
            ? 'bg-accent-soft text-accent-text'
            : 'bg-sunken text-ink-3 hover:text-ink'}"
          onclick={() => (lampFilter = 'all')}
        >全部 ({lampCounts.all})</button>
        <button
          type="button"
          role="tab"
          aria-selected={lampFilter === 'constant'}
          class="rounded-full px-2 py-0.5 text-[11px] font-medium whitespace-nowrap tabular-nums transition {lampFilter === 'constant'
            ? 'bg-accent-soft text-accent-text'
            : 'bg-sunken text-ink-3 hover:text-ink'}"
          onclick={() => (lampFilter = 'constant')}
        >🔵 常驻 ({lampCounts.constant})</button>
        <button
          type="button"
          role="tab"
          aria-selected={lampFilter === 'selective'}
          class="rounded-full px-2 py-0.5 text-[11px] font-medium whitespace-nowrap tabular-nums transition {lampFilter === 'selective'
            ? 'bg-ok-soft text-ok-text'
            : 'bg-sunken text-ink-3 hover:text-ink'}"
          onclick={() => (lampFilter = 'selective')}
        >🟢 关键词 ({lampCounts.selective})</button>
        <button
          type="button"
          role="tab"
          aria-selected={lampFilter === 'disabled'}
          class="rounded-full px-2 py-0.5 text-[11px] font-medium whitespace-nowrap tabular-nums transition {lampFilter === 'disabled'
            ? 'bg-raised text-ink ring-1 ring-line'
            : 'bg-sunken text-ink-3 hover:text-ink'}"
          onclick={() => (lampFilter = 'disabled')}
        >已停用 ({lampCounts.disabled})</button>
      </div>
    </div>

    {#if isCreatingNewDraft && draft}
      <div class="border-b border-line bg-sunken/35 px-3 py-2.5">
        {@render entryEditor(draft, false)}
      </div>
    {/if}

    {#if visibleEntries.length === 0 && !isCreatingNewDraft}
      <p class="px-3 py-5 text-center text-xs text-ink-3">
        {search.trim() || lampFilter !== 'all' ? '无匹配词条' : '暂无词条'}
      </p>
    {:else}
      <ul class="space-y-1.5 p-2">
        {#each visibleEntries as entry, i (uniqueKey(entry.id, i))}
          {const open = $derived(openEntryId === entry.id && draft !== null)}
          {const keywords = $derived([...entry.primary_keywords, ...entry.secondary_keywords])}
          <li class="rounded-lg border border-line {entry.enabled ? 'bg-raised' : 'bg-sunken/40'}">
            <div class="flex items-center gap-1.5 px-2">
              <button type="button" class="min-h-[54px] min-w-0 flex-1 space-y-1 rounded-md py-2 text-left" aria-expanded={open} onclick={() => openEditor(entry)}>
                <span class="flex min-w-0 items-center gap-1.5 text-[11px]">
                  <span class="shrink-0" title={entry.always_active ? '常驻' : '关键词触发'}>{entry.always_active ? '🔵' : '🟢'}</span>
                  <span class="min-w-0 flex-1 truncate text-xs font-semibold {entry.enabled ? 'text-ink' : 'text-ink-3'}">{entry.title || '未命名条目'}</span>
                  <span class="shrink-0 rounded-full bg-sunken px-1.5 py-0.5 text-ink-2">{formatLorePosition(entry.position, entry.depth, entry.role)}</span>
                  {#if (entry.sticky ?? 0) > 0}
                    <span class="shrink-0 rounded-full bg-warn-soft px-1 py-0.5 text-warn-text tabular-nums" title="粘性 {entry.sticky} 轮">📌{entry.sticky}</span>
                  {/if}
                  <span class="shrink-0 rounded-full bg-sunken px-1.5 py-0.5 text-ink-2 tabular-nums" title="优先级 {entry.priority}">{entry.priority}</span>
                  <ChevronRight size={12} class="shrink-0 text-ink-3 transition-transform {open ? 'rotate-90' : ''}" />
                </span>
                <span class="flex min-w-0 items-center gap-1 text-[11px]">
                  {#if keywords.length}
                    <span class="flex max-w-[74%] min-w-0 items-center gap-0.5">
                      {#each keywords.slice(0, 4) as keyword, ki (uniqueKey(keyword, ki))}
                        <span class="min-w-0 truncate rounded-sm bg-sunken px-1 py-0.5 text-ink-2" title={keyword}>{keyword}</span>
                      {/each}
                      {#if keywords.length > 4}
                        <span class="shrink-0 rounded-sm bg-sunken px-1 py-0.5 text-ink-3">+{keywords.length - 4}</span>
                      {/if}
                    </span>
                  {/if}
                  <span class="min-w-0 flex-1 truncate text-ink-3">{entry.content}</span>
                </span>
              </button>
              <Switch
                checked={entry.enabled}
                disabled={busy}
                label="启用 {entry.title}"
                onchange={(enabled) => void onSaveEntry({ ...$state.snapshot(entry), enabled, user_modified: true })}
              />
            </div>

            {#if open && draft}
              <div class="border-t border-line bg-sunken/35 p-2.5">
                {@render entryEditor(draft, true)}
              </div>
            {/if}
          </li>
        {/each}
      </ul>
    {/if}

    {#if pagedEntries.totalPages > 1}
      <div class="flex items-center justify-between gap-2 border-t border-line bg-sunken/30 px-2.5 py-1.5 text-[11px] text-ink-2">
        <span class="tabular-nums text-ink-3">共 {pagedEntries.total} 条</span>
        <div class="flex items-center gap-1.5">
          <button
            type="button"
            class="btn h-6 gap-0.5 px-1.5 text-[11px]"
            aria-label="上一页"
            disabled={pagedEntries.page <= 1}
            onclick={() => {
              currentPage = Math.max(1, pagedEntries.page - 1);
              openEntryId = null;
              draft = null;
            }}
          ><ChevronLeft size={12} />上一页</button>
          <span class="min-w-[54px] text-center font-medium tabular-nums">{pagedEntries.page} / {pagedEntries.totalPages} 页</span>
          <button
            type="button"
            class="btn h-6 gap-0.5 px-1.5 text-[11px]"
            aria-label="下一页"
            disabled={pagedEntries.page >= pagedEntries.totalPages}
            onclick={() => {
              currentPage = Math.min(pagedEntries.totalPages, pagedEntries.page + 1);
              openEntryId = null;
              draft = null;
            }}
          >下一页<ChevronRight size={12} /></button>
        </div>
      </div>
    {/if}
  </section>
</div>

{#snippet entryEditor(item: RpLoreEntry, isExisting: boolean)}
  <div class="space-y-2.5">
    <div class="flex flex-wrap items-center gap-2">
      <input
        class="field h-8 min-w-[140px] flex-1 px-2 text-xs"
        bind:value={item.title}
        placeholder="条目标题"
        aria-label="条目标题"
      />
      <div class="inline-flex shrink-0 rounded-lg border border-line bg-surface p-0.5 text-[11px]" role="group" aria-label="触发模式">
        <button
          type="button"
          class="rounded-md px-2 py-1 font-medium transition {item.always_active ? 'bg-accent-soft text-accent-text' : 'text-ink-3 hover:text-ink'}"
          aria-pressed={item.always_active}
          onclick={() => (item.always_active = true)}
        >🔵 常驻</button>
        <button
          type="button"
          class="rounded-md px-2 py-1 font-medium transition {!item.always_active ? 'bg-ok-soft text-ok-text' : 'text-ink-3 hover:text-ink'}"
          aria-pressed={!item.always_active}
          onclick={() => (item.always_active = false)}
        >🟢 关键词</button>
      </div>
    </div>

    {#if !item.always_active}
      <div class="space-y-2 rounded-lg border border-line/80 bg-surface p-2.5">
        <label class="block text-[11px] text-ink-2">
          <span class="mb-1 block">主关键词（{item.is_regex ? '每行一条正则' : '逗号分隔'}）</span>
          {#if item.is_regex}
            <textarea
              class="field px-2 py-1.5 font-mono text-xs"
              rows="2"
              bind:value={primaryKwText}
              placeholder="每行一条正则"
            ></textarea>
          {:else}
            <input
              class="field h-8 px-2 text-xs"
              bind:value={primaryKwText}
              placeholder="逗号分隔"
            />
          {/if}
        </label>

        <div class="grid gap-2 sm:grid-cols-[110px_1fr]">
          <label class="block text-[11px] text-ink-2">
            <span class="mb-1 block">次关键词逻辑</span>
            <Select
              class="h-8 w-full px-2 text-xs"
              title="次关键词逻辑"
              value={item.secondary_logic}
              options={(['and_any', 'and_all', 'not_any', 'not_all'] as const).map((logic) => ({ value: logic, label: formatSecondaryLogic(logic) }))}
              onchange={(v) => (item.secondary_logic = v as RpLoreSecondaryLogic)}
            />
          </label>
          <label class="block text-[11px] text-ink-2">
            <span class="mb-1 block">次关键词（可选）</span>
            {#if item.is_regex}
              <textarea class="field px-2 py-1.5 font-mono text-xs" rows="2" bind:value={secondaryKwText} placeholder="每行一条正则"></textarea>
            {:else}
              <input class="field h-8 px-2 text-xs" bind:value={secondaryKwText} placeholder="逗号分隔" />
            {/if}
          </label>
        </div>

        <div class="flex flex-wrap items-center gap-x-4 gap-y-1.5 text-[11px] text-ink-2">
          <label class="flex items-center gap-1.5">
            <input type="checkbox" checked={item.is_regex} onchange={(e) => setRegex(item, e.currentTarget.checked)} />正则
          </label>
          <label class="flex items-center gap-1.5">
            <input type="checkbox" bind:checked={item.case_sensitive} />区分大小写
          </label>
          <label class="flex items-center gap-1.5">
            <input type="checkbox" bind:checked={item.match_whole_words} />全词匹配
          </label>
        </div>
      </div>
    {/if}

    <fieldset class="grid grid-cols-2 gap-2 rounded-lg border border-line bg-surface p-2.5 sm:grid-cols-3">
      <legend class="px-1 text-xs font-medium text-ink">注入位置</legend>
      <label class="block text-[11px] text-ink-2">
        <span class="mb-1 block">位置</span>
        <Select
          class="h-8 w-full px-2 text-xs"
          title="注入位置"
          bind:value={item.position}
          options={(['before_char', 'after_char', 'an_top', 'an_bottom', 'at_depth'] satisfies RpLorePosition[]).map((position) => ({
            value: position,
            label: position === 'at_depth' ? '对话深度 @D' : formatLorePosition(position),
          }))}
        />
      </label>
      {#if item.position === 'at_depth'}
        <label class="block text-[11px] text-ink-2">
          <span class="mb-1 block">深度（0–99）</span>
          <input type="number" min="0" max="99" class="field h-8 px-2 text-xs tabular-nums" bind:value={item.depth} />
        </label>
        <label class="block text-[11px] text-ink-2">
          <span class="mb-1 block">注入角色</span>
          <Select
            class="h-8 w-full px-2 text-xs"
            title="注入角色"
            bind:value={item.role}
            options={[{ value: 'system', label: '系统' }, { value: 'user', label: '用户' }, { value: 'assistant', label: '助手' }]}
          />
        </label>
      {/if}
      <label class="block text-[11px] text-ink-2">
        <span class="mb-1 block">优先级</span>
        <input type="number" class="field h-8 px-2 text-xs tabular-nums" bind:value={item.priority} />
      </label>
      <label class="block text-[11px] text-ink-2">
        <span class="mb-1 block">触发概率 %</span>
        <input type="number" min="0" max="100" class="field h-8 px-2 text-xs tabular-nums" bind:value={item.probability} />
      </label>
    </fieldset>

    <fieldset class="space-y-2 rounded-lg border border-line bg-surface p-2.5">
      <legend class="px-1 text-xs font-medium text-ink">时序与递归</legend>
      <div class="grid grid-cols-3 gap-2">
        {#each [{ key: 'sticky', label: '粘性' }, { key: 'cooldown', label: '冷却' }, { key: 'delay', label: '延迟' }] as const as timing (timing.key)}
          <label class="block text-[11px] text-ink-2">
            <span class="mb-1 block">{timing.label}（轮）</span>
            <input type="number" min="0" step="1" class="field h-8 px-2 text-xs tabular-nums" bind:value={item[timing.key]} />
          </label>
        {/each}
      </div>
      <div class="flex flex-wrap gap-x-4 gap-y-1 text-[11px] text-ink-2">
        <label class="flex min-h-8 items-center gap-1.5"><input type="checkbox" bind:checked={item.exclude_recursion} />不被递归触发</label>
        <label class="flex min-h-8 items-center gap-1.5"><input type="checkbox" bind:checked={item.prevent_recursion} />不触发后续递归</label>
      </div>
    </fieldset>

    <label class="block text-[11px] text-ink-2">
      <span class="mb-1 block">正文</span>
      <textarea
        class="field min-h-24 px-2.5 py-2 text-xs leading-relaxed"
        rows="4"
        bind:value={item.content}
        placeholder="填写命中后注入的设定或说明文本"
      ></textarea>
    </label>

    <div class="flex flex-wrap items-center gap-2">
      {#if isExisting}
        <button
          type="button"
          class="btn btn-quiet mr-auto h-7 gap-1 px-2 text-xs text-danger-text"
          disabled={busy}
          onclick={async () => {
            if (await onDeleteEntry(item.id) === false) return;
            openEntryId = null;
            draft = null;
          }}
        ><Trash2 size={12} />删除</button>
      {/if}
      <button
        type="button"
        class="btn btn-quiet h-7 px-2.5 text-xs"
        disabled={busy}
        onclick={() => {
          openEntryId = null;
          draft = null;
        }}
      >取消</button>
      <button
        type="button"
        class="btn btn-primary h-7 px-3 text-xs"
        disabled={busy || !item.title.trim()}
        onclick={() => void submitDraft()}
      >保存</button>
    </div>
  </div>
{/snippet}
