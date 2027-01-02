<script lang="ts">
  import Select from '$lib/components/ui/Select.svelte';
  import Download from 'lucide-svelte/icons/download';
  import Plus from 'lucide-svelte/icons/plus';
  import RotateCcw from 'lucide-svelte/icons/rotate-ccw';
  import Upload from 'lucide-svelte/icons/upload';
  import { untrack } from 'svelte';
  import { api, errorText } from '$lib/api';
  import type { RpLoreEntry, RpLoreSecondaryLogic } from '$lib/api/assistant-rp';
  import { data } from '$lib/stores/data.svelte';
  import { upsert } from '$lib/stores/resource.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import type { JsonValue, KnowledgePackSummary, LoreEntry } from '$lib/types';
  import { uniqueKey } from '$lib/utils/dedupe';
  import { forumTitle } from '$lib/utils/format';
  import { loreCategoryText } from '$lib/utils/labels';
  import { formatLorePosition, readImportFile, triggerJsonDownload } from '../ai/rp-display';
  import Badge from '../ui/Badge.svelte';
  import Field from '../ui/Field.svelte';
  import ListInput from '../ui/ListInput.svelte';
  import Modal from '../ui/Modal.svelte';
  import State from '../ui/State.svelte';
  import Switch from '../ui/Switch.svelte';
  import KnowledgeSyncBar from '../knowledge/KnowledgeSyncBar.svelte';
  import BulkKeywordsModal from './BulkKeywordsModal.svelte';
  import { newLore } from './factory';

  let {
    initialPackId = null,
    fid = null,
  }: {
    initialPackId?: string | null;
    fid?: number | null;
  } = $props();

  let draft = $state<RpLoreEntry | null>(null);
  let bulkOpen = $state(false);
  let search = $state('');
  let filterKey = $state<string>('all');
  let packs = $state<KnowledgePackSummary[]>([]);
  let busy = $state(false);
  let resetting = $state(false);
  let importInputEl = $state<HTMLInputElement>();

  $effect(() => data.lore.ensure());
  $effect(() => {
    const requested = initialPackId;
    if (requested) {
      untrack(() => {
        filterKey = `pack:${requested}`;
      });
    }
  });

  let packsSeq = 0;
  $effect(() => {
    const currentFid = fid && fid > 0 ? fid : undefined;
    const mine = ++packsSeq;
    let alive = true;
    void api
      .knowledgePacks(currentFid)
      .then((res) => {
        if (alive && mine === packsSeq) packs = res.packs;
      })
      .catch(() => {
        // 忽略词库包元数据加载失败，列表仍可浏览
      });
    return () => {
      alive = false;
    };
  });

  const selectedPackId = $derived(filterKey.startsWith('pack:') ? filterKey.slice(5) : null);
  const selectedPack = $derived(selectedPackId ? packs.find((p) => p.id === selectedPackId) ?? null : null);

  const list = $derived(
    data.lore.value
      .filter((e) => {
        if (filterKey === 'forum') {
          if (e.scope !== 'forum') return false;
          if (fid && fid > 0 && e.fid !== fid) return false;
        } else if (filterKey === 'custom') {
          if (e.pack_id) return false;
        } else if (selectedPackId) {
          if (e.pack_id !== selectedPackId) return false;
        }
        if (!search.trim()) return true;
        const hay = `${e.title} ${e.category} ${e.content} ${e.primary_keywords.join(' ')} ${e.secondary_keywords.join(' ')}`.toLowerCase();
        return hay.includes(search.trim().toLowerCase());
      })
      .toSorted((a, b) => a.priority - b.priority),
  );

  const existing = $derived(!!draft && data.lore.value.some((e) => e.id === draft?.id));
  const valid = $derived(
    !!draft &&
      draft.title.trim().length > 0 &&
      draft.content.trim().length > 0 &&
      (draft.always_active || draft.primary_keywords.length > 0),
  );

  async function save(entry: RpLoreEntry) {
    busy = true;
    try {
      const normalized: RpLoreEntry = {
        ...entry,
        fid: entry.scope === 'forum' ? (entry.fid && entry.fid > 0 ? entry.fid : fid && fid > 0 ? fid : null) : null,
        position: entry.position || 'before_char',
        depth:
          entry.position === 'at_depth'
            ? Math.max(0, Math.min(99, Math.round(Number(entry.depth ?? 4))))
            : entry.depth ?? 4,
        probability:
          typeof entry.probability === 'number'
            ? Math.max(0, Math.min(100, Math.round(entry.probability)))
            : 100,
        user_modified: true,
        updated_at: new Date().toISOString(),
      };
      data.lore.value = upsert(data.lore.value, (await api.rp.saveLore(normalized)) as LoreEntry);
      draft = null;
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      busy = false;
    }
  }

  async function importPackFile(event: Event) {
    const el = event.currentTarget as HTMLInputElement;
    const file = el.files?.[0];
    el.value = '';
    if (!file || busy) return;
    busy = true;
    try {
      const parsed = await readImportFile(file, { allowPng: false });
      const res = await api.rp.importLorePack({
        name: file.name.replace(/\.json$/i, ''),
        json: parsed.json as JsonValue,
      });
      await reloadLore();
      filterKey = `pack:${res.meta.id}`;
      ui.toast(`已导入 ${res.entry_count} 条词条`, 'success');
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      busy = false;
    }
  }

  async function exportCurrentPack() {
    if (busy) return;
    busy = true;
    try {
      if (selectedPackId) {
        const exported = await api.rp.exportLorePack(selectedPackId);
        triggerJsonDownload(selectedPack?.name || selectedPackId, exported);
      } else {
        triggerJsonDownload('worldbook-export', list);
      }
      ui.toast('已导出', 'success');
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      busy = false;
    }
  }

  async function quickPatch(entry: LoreEntry, patch: Partial<LoreEntry>) {
    if (busy) return;
    busy = true;
    try {
      const next: LoreEntry = {
        ...$state.snapshot(entry),
        ...patch,
        user_modified: true,
        updated_at: new Date().toISOString(),
      };
      data.lore.value = upsert(data.lore.value, await api.saveLore(next));
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      busy = false;
    }
  }

  async function remove(entry: LoreEntry | RpLoreEntry) {
    const { ok } = await ui.ask({
      title: `删除「${entry.title}」？`,
      body: '巡检、分析和助手都不会再参考这条吧规。',
      okLabel: '删除',
      danger: true,
    });
    if (!ok) return;
    try {
      await api.deleteLore(entry.id);
      data.lore.value = data.lore.value.filter((e) => e.id !== entry.id);
      draft = null;
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    }
  }

  async function reloadLore() {
    const currentFid = fid && fid > 0 ? fid : undefined;
    const mine = ++packsSeq;
    await Promise.all([
      data.lore.load(),
      api
        .knowledgePacks(currentFid)
        .then((res) => {
          if (mine === packsSeq) packs = res.packs;
        })
        .catch(() => {
          // 忽略词库包元数据加载失败，列表仍可浏览
        }),
    ]);
  }

  async function resetPack() {
    if (!selectedPackId || resetting) return;
    const { ok } = await ui.ask({
      title: `恢复「${selectedPack?.name ?? selectedPackId}」默认词条？`,
      body: '该词库包内手动修改过的内置词条将恢复为默认内容。',
      okLabel: '恢复默认',
      danger: true,
    });
    if (!ok) return;
    resetting = true;
    try {
      const res = await api.resetKnowledgePack(selectedPackId, fid && fid > 0 ? fid : undefined);
      packs = res.packs;
      await data.lore.load();
      ui.toast('已恢复该词库包默认词条', 'success');
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      resetting = false;
    }
  }
</script>

<input
  bind:this={importInputEl}
  type="file"
  accept=".json,application/json"
  class="sr-only"
  onchange={importPackFile}
/>

<div class="mb-2.5 flex flex-wrap items-center gap-1.5" data-testid="lore-filter-bar">
  <Select
    class="h-7 w-auto min-w-[140px] px-2 text-xs"
    ariaLabel="筛选词库来源"
    title="筛选词库来源"
    bind:value={filterKey}
    options={[
      { value: 'all', label: `全部词条（${data.lore.value.length}）` },
      { value: 'forum', label: '本吧专属' },
      { value: 'custom', label: '自定义词条' },
      ...packs.map((pack) => ({ value: `pack:${pack.id}`, label: `${pack.name}（${pack.entry_count}）` })),
    ]}
  />
  <input
    class="field h-7 min-w-[140px] flex-1 px-2 text-xs"
    bind:value={search}
    placeholder="搜索吧规或关键词"
    aria-label="搜索吧规"
  />
  <button
    type="button"
    class="btn h-7 gap-1 px-2 text-xs"
    disabled={busy}
    onclick={() => importInputEl?.click()}
  >
    <Upload size={12} />导入
  </button>
  <button
    type="button"
    class="btn h-7 gap-1 px-2 text-xs"
    disabled={busy || (!selectedPackId && list.length === 0)}
    onclick={() => void exportCurrentPack()}
  >
    <Download size={12} />导出
  </button>
  {#if selectedPackId}
    <button
      type="button"
      class="btn h-7 gap-1 px-2 text-xs"
      disabled={resetting}
      data-testid="lore-reset-pack-btn"
      onclick={() => void resetPack()}
    >
      <RotateCcw size={12} />
      <span>{resetting ? '恢复中…' : '恢复默认'}</span>
    </button>
  {/if}
  <button
    type="button"
    class="btn btn-primary h-7 gap-1 px-2.5 text-xs"
    onclick={() =>
      (draft = {
        ...newLore({
          scope: filterKey === 'forum' && fid && fid > 0 ? 'forum' : 'global',
          fid: filterKey === 'forum' && fid && fid > 0 ? fid : null,
        }),
        position: 'before_char',
        depth: 4,
        case_sensitive: false,
        whole_word: false,
        probability: 100,
      })}
  >
    <Plus size={12} />添加吧规
  </button>
</div>

<div class="mb-2.5">
  <KnowledgeSyncBar compact onSynced={reloadLore} />
</div>

{#if !data.lore.loaded}
  {#if data.lore.error}<State title="吧规词库加载失败" text={data.lore.error} retry={() => data.lore.load()} />{:else}<State loading />{/if}
{:else}
  <ul class="divide-y divide-line rounded-lg border border-line bg-panel">
    {#each list as entry, __i (uniqueKey(entry.id, __i))}
      {const rpEntry = $derived(entry as RpLoreEntry)}
      {const posLabel = $derived(formatLorePosition(rpEntry.position, rpEntry.depth))}
      <li class="flex items-center gap-2 px-2.5 py-1.5 {entry.enabled ? '' : 'opacity-55'}">
        <span
          class="shrink-0 text-xs leading-none"
          title={entry.always_active ? '蓝灯常驻' : '绿灯关键词触发'}
          aria-label={entry.always_active ? '常驻' : '关键词触发'}
        >{entry.always_active ? '🔵' : '🟢'}</span>
        <button
          type="button"
          class="min-w-0 flex-1 text-left"
          onclick={() => (draft = { position: 'before_char', depth: 4, case_sensitive: false, whole_word: false, probability: 100, ...$state.snapshot(rpEntry) })}
        >
          <div class="flex flex-wrap items-center gap-1">
            <span class="truncate text-xs font-medium text-ink">{entry.title}</span>
            <Badge tone={entry.always_active ? 'info' : 'success'}>{entry.always_active ? '常驻' : '触发'}</Badge>
            <span class="shrink-0 rounded-sm bg-sunken px-1.5 py-0.5 font-mono text-[10px] text-ink-2">{posLabel}</span>
            <Badge tone={entry.scope === 'forum' ? 'info' : 'neutral'}>{entry.scope === 'forum' ? '本吧' : '全局'}</Badge>
            <Badge>{loreCategoryText(entry.category)}</Badge>
            {#if entry.shared_with_assistant}<Badge tone="info">助手可用</Badge>{/if}
            {#if entry.shared_with_analysis}<Badge tone="neutral">分析</Badge>{/if}
          </div>
          <p class="mt-0.5 line-clamp-1 text-[11px] text-ink-2">{entry.content}</p>
          {#if !entry.always_active && entry.primary_keywords.length > 0}
            <div class="mt-0.5 flex flex-wrap items-center gap-1">
              {#each entry.primary_keywords.slice(0, 6) as kw, ki (uniqueKey(kw, ki))}
                <span class="rounded-sm bg-sunken px-1 py-0.25 text-[10px] text-ink-3">{kw}</span>
              {/each}
              {#if entry.primary_keywords.length > 6}
                <span class="text-[10px] text-ink-3">+{entry.primary_keywords.length - 6}</span>
              {/if}
            </div>
          {/if}
        </button>
        <input
          type="number"
          class="field h-6 w-14 shrink-0 px-1.5 text-center text-[11px] tabular-nums max-md:h-9 pointer-coarse:h-9"
          aria-label="优先级 {entry.title}"
          title="优先级（数值越小越靠前）"
          value={entry.priority}
          onchange={(e) => {
            const val = Number((e.currentTarget as HTMLInputElement).value);
            if (Number.isFinite(val) && val !== entry.priority) {
              void quickPatch(entry, { priority: Math.round(val) });
            }
          }}
        />
        <Switch checked={entry.enabled} label="启用 {entry.title}" onchange={(enabled) => void quickPatch(entry, { enabled })} />
      </li>
    {:else}
      <li class="p-4"><State compact title={search ? '暂无相关吧规' : '暂无吧规'} /></li>
    {/each}
  </ul>
{/if}

{#if draft}
  {const entry = $derived(draft)}
  <Modal title={existing ? '编辑吧规' : '添加吧规'} width={640} locked={busy} onclose={() => (draft = null)}>
    <div class="flex flex-col gap-3">
      <div class="grid gap-2.5 md:grid-cols-[1fr_120px_84px]">
        <Field label="标题"><input class="field h-8 px-2.5 text-xs" bind:value={entry.title} placeholder="例如：禁止引流" /></Field>
        <Field label="分类"><input class="field h-8 px-2.5 text-xs" bind:value={entry.category} /></Field>
        <Field label="优先级"><input class="field h-8 px-2 text-xs tabular-nums" type="number" bind:value={entry.priority} /></Field>
      </div>

      <div class="grid gap-2.5 md:grid-cols-2">
        <Field label="生效范围">
          <Select
            class="h-8 w-full px-2 text-xs"
            title="生效范围"
            value={entry.scope}
            options={[{ value: 'global', label: '全局生效' }, { value: 'forum', label: '仅指定贴吧' }]}
            onchange={(v) => {
              const nextScope = v as 'global' | 'forum';
              entry.scope = nextScope;
              if (nextScope === 'global') entry.fid = null;
              else if (!entry.fid) entry.fid = fid ?? data.managed[0]?.fid ?? data.forums.value[0]?.fid ?? null;
            }}
          />
        </Field>
        {#if entry.scope === 'forum'}
          <Field label="适用贴吧">
            <Select
              class="h-8 w-full px-2 text-xs"
              title="适用贴吧"
              value={entry.fid ?? ''}
              options={[{ value: '', label: '选择贴吧' }, ...data.forums.value.map((f) => ({ value: f.fid, label: forumTitle(f.fname) }))]}
              onchange={(v) => {
                const n = Number(v);
                entry.fid = n > 0 ? n : null;
              }}
            />
          </Field>
        {/if}
      </div>

      <Field label="内容与释义">
        <textarea class="field px-2.5 py-2 text-xs" rows="4" bind:value={entry.content} placeholder="写清楚词义、什么算违规、什么不算"></textarea>
      </Field>

      <div class="flex flex-wrap items-center gap-2">
        <div class="inline-flex shrink-0 rounded-lg border border-line bg-panel p-0.5 text-xs" role="radiogroup" aria-label="触发模式">
          <button
            type="button"
            class="rounded-md px-2.5 py-1 font-medium transition {entry.always_active ? 'bg-accent-soft text-accent-text' : 'text-ink-3 hover:text-ink'}"
            aria-pressed={entry.always_active}
            onclick={() => (entry.always_active = true)}
          >🔵 常驻</button>
          <button
            type="button"
            class="rounded-md px-2.5 py-1 font-medium transition {!entry.always_active ? 'bg-ok-soft text-ok-text' : 'text-ink-3 hover:text-ink'}"
            aria-pressed={!entry.always_active}
            onclick={() => (entry.always_active = false)}
          >🟢 关键词触发</button>
        </div>
      </div>
      {#if !entry.always_active}
        <div class="flex flex-col gap-1.5">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <span class="text-xs font-medium text-ink-2">出现以下任一词时参考</span>
            <button type="button" class="btn btn-quiet h-7 gap-1 px-2 text-xs text-ink-2" onclick={() => (bulkOpen = true)}>
              <Upload size={12} />批量导入关键词
            </button>
          </div>
          <ListInput raw={entry.is_regex} bind:values={entry.primary_keywords} label="主要关键词" />
        </div>
        <div class="grid gap-2.5 md:grid-cols-[150px_1fr]">
          <Field label="附加条件">
            <Select
              class="h-8 w-full px-2 text-xs"
              title="附加条件"
              value={entry.secondary_logic}
              options={[
                { value: 'and_any', label: '任一' },
                { value: 'and_all', label: '全部' },
                { value: 'not_any', label: '均不含' },
                { value: 'not_all', label: '不全含' },
              ]}
              onchange={(v) => (entry.secondary_logic = v as RpLoreSecondaryLogic)}
            />
          </Field>
          <Field label="附加关键词"><ListInput raw={entry.is_regex} bind:values={entry.secondary_keywords} label="附加关键词" /></Field>
        </div>
        <div class="flex flex-wrap items-center gap-4 text-xs text-ink-2">
          <label class="flex items-center gap-2"><input type="checkbox" bind:checked={entry.is_regex} />正则</label>
          <label class="flex items-center gap-2"><input type="checkbox" bind:checked={entry.case_sensitive} />区分大小写</label>
          <label class="flex items-center gap-2"><input type="checkbox" bind:checked={entry.whole_word} />全词匹配</label>
        </div>
      {/if}

      <div class="grid grid-cols-2 gap-2.5 sm:grid-cols-3">
        <Field label="插入位置">
          <Select
            class="h-8 w-full px-2 text-xs"
            title="插入位置"
            bind:value={entry.position}
            options={[
              { value: 'before_char', label: '角色前' },
              { value: 'after_char', label: '角色后' },
              { value: 'at_depth', label: '深度 @D' },
            ]}
          />
        </Field>
        {#if entry.position === 'at_depth'}
          <Field label="深度">
            <input type="number" min="0" max="99" class="field h-8 px-2 text-xs tabular-nums" bind:value={entry.depth} />
          </Field>
        {/if}
        <Field label="触发概率 %">
          <input type="number" min="0" max="100" class="field h-8 px-2 text-xs tabular-nums" bind:value={entry.probability} />
        </Field>
      </div>

      <div class="grid gap-2.5 md:grid-cols-2">
        <Field label="正例（命中 / 违规示例）">
          <ListInput bind:values={entry.positive_examples} label="正例" placeholder="回车添加示例" />
        </Field>
        <Field label="反例（正常讨论 / 放行示例）">
          <ListInput bind:values={entry.negative_examples} label="反例" placeholder="回车添加示例" />
        </Field>
      </div>

      <div class="flex flex-wrap items-center gap-4 text-xs text-ink-2">
        <label class="flex items-center gap-2"><input type="checkbox" bind:checked={entry.shared_with_assistant} />同步给全局 AI 助手</label>
        <label class="flex items-center gap-2"><input type="checkbox" bind:checked={entry.shared_with_analysis} />用于巡检与用户分析</label>
      </div>
    </div>
    {#snippet footer()}
      {#if existing}<button type="button" class="btn btn-quiet mr-auto h-8 px-2.5 text-xs text-danger-text" disabled={busy} onclick={() => remove($state.snapshot(entry))}>删除</button>{/if}
      <button type="button" class="btn h-8 px-3 text-xs" disabled={busy} onclick={() => (draft = null)}>取消</button>
      <button type="button" class="btn btn-primary h-8 px-3 text-xs" disabled={busy || !valid} onclick={() => save($state.snapshot(entry))}>保存</button>
    {/snippet}
  </Modal>
{/if}

{#if bulkOpen && draft}
  <BulkKeywordsModal
    existing={draft.primary_keywords}
    onimport={(added) => {
      if (!draft) return;
      draft.primary_keywords = [...draft.primary_keywords, ...added];
      ui.toast(`已填入 ${added.length} 条关键词，记得点击保存`, 'success');
    }}
    onclose={() => (bulkOpen = false)}
  />
{/if}
