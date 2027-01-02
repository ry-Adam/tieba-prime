<script lang="ts">
  import Select from '$lib/components/ui/Select.svelte';
  import { SvelteSet } from 'svelte/reactivity';
  import { uniqueKey } from '$lib/utils/dedupe';
  import ArrowDown from 'lucide-svelte/icons/arrow-down';
  import ArrowUp from 'lucide-svelte/icons/arrow-up';
  import ChevronRight from 'lucide-svelte/icons/chevron-right';
  import Plus from 'lucide-svelte/icons/plus';
  import { api, errorText } from '$lib/api';
  import { data } from '$lib/stores/data.svelte';
  import { upsert } from '$lib/stores/resource.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import type { TextCleaner, TextCleanerStage } from '$lib/types';
  import type { RpTextCleaner, RpTextCleanerStage } from '$lib/api/assistant-rp';
  import { formatCleanerStage } from '../ai/rp-display';
  import Field from '../ui/Field.svelte';
  import InfoTip from '../ui/InfoTip.svelte';
  import Modal from '../ui/Modal.svelte';
  import State from '../ui/State.svelte';
  import Switch from '../ui/Switch.svelte';
  import { newCleaner } from './factory';

  let draft = $state<TextCleaner | null>(null);
  let trial = $state('');
  let busy = $state(false);
  const expandedGroups = new SvelteSet<string>();
  $effect(() => data.cleaners.ensure());

  const STAGES: Array<{ value: RpTextCleanerStage; label: string; hint: string }> = [
    { value: 'pre_match', label: '判断之前', hint: '去掉插入符号与干扰字符，让变体写法（如加号隔开）也能被识别' },
    { value: 'post_model', label: '判断之后', hint: '整理模型给出的理由' },
    { value: 'ai_display', label: '仅显示', hint: '只在助手界面渲染回复时生效，不改变历史记录' },
    { value: 'prompt_only', label: '提示词', hint: '发送给模型前处理提示词文本' },
    { value: 'user_input', label: '用户输入', hint: '用户消息进入上下文前处理' },
  ];

  function stageBadgeClass(stage: string): string {
    if (stage === 'ai_display') return 'bg-accent-soft text-accent-text';
    if (stage === 'prompt_only') return 'bg-warn-soft text-warn-text';
    if (stage === 'user_input') return 'bg-ok-soft text-ok-text';
    return 'bg-sunken text-ink-3';
  }

  type CleanerEntry =
    | { kind: 'single'; item: TextCleaner; index: number }
    | { kind: 'group'; key: string; title: string; items: Array<{ item: TextCleaner; index: number }> };

  const GROUP_TAIL_RE = /^(.+?)\s*([❶-❿➊-➓①-⑩⒈-⒑㈠-㈩](?:\s*[→=]\s*\d+)?|[A-Z]|[0-9]+)$/;

  function buildEntries(list: TextCleaner[], stageKey: string): CleanerEntry[] {
    // eslint-disable-next-line svelte/prefer-svelte-reactivity -- local grouping Maps inside pure helper
    const groups = new Map<string, Array<{ item: TextCleaner; index: number; tail: string }>>();
    // eslint-disable-next-line svelte/prefer-svelte-reactivity -- local index Map inside pure helper
    const firstIndex = new Map<string, number>();
    list.forEach((item, index) => {
      const m = item.name.trim().match(GROUP_TAIL_RE);
      if (!m) return;
      const base = m[1].trim();
      if (!base) return;
      const arr = groups.get(base) ?? [];
      arr.push({ item, index, tail: m[2] });
      groups.set(base, arr);
      if (!firstIndex.has(base)) firstIndex.set(base, index);
    });

    const emittedGroups = new SvelteSet<string>();
    const out: CleanerEntry[] = [];
    list.forEach((item, index) => {
      const m = item.name.trim().match(GROUP_TAIL_RE);
      const base = m?.[1].trim();
      const bucket = base ? groups.get(base) : undefined;
      if (base && bucket && bucket.length >= 3) {
        if (emittedGroups.has(base)) return;
        emittedGroups.add(base);
        const first = bucket[0].tail;
        const last = bucket[bucket.length - 1].tail;
        const range = first && last && first !== last ? ` ${first}–${last}` : '';
        out.push({
          kind: 'group',
          key: `${stageKey}:${base}`,
          title: `${base}${range}（${bucket.length} 项）`,
          items: bucket.map(({ item: gItem, index: gIdx }) => ({ item: gItem, index: gIdx })),
        });
      } else {
        out.push({ kind: 'single', item, index });
      }
    });
    return out;
  }

  function toggleGroupExpand(key: string) {
    if (expandedGroups.has(key)) expandedGroups.delete(key);
    else expandedGroups.add(key);
  }

  function groupExample(items: TextCleaner[]): string {
    const literals = items.filter((it) => !it.is_regex && it.pattern.length > 0 && it.pattern.length <= 4);
    if (!literals.length) return '';
    const sample = literals.slice(0, 2);
    const from = sample.map((it) => it.pattern).join('');
    const to = sample.map((it) => it.replacement).join('');
    if (!from) return '';
    return `例：${from} → ${to || '（删除）'}`;
  }

  async function toggleGroupEnabled(items: TextCleaner[], enabled: boolean) {
    busy = true;
    try {
      const saved = await Promise.all(items.map((it) => api.saveCleaner({ ...$state.snapshot(it), enabled })));
      let next = data.cleaners.value;
      for (const s of saved) next = upsert(next, s);
      data.cleaners.value = next;
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      busy = false;
    }
  }
  const sorted = $derived(data.cleaners.value.toSorted((a, b) => a.order - b.order));
  const existing = $derived(!!draft && data.cleaners.value.some((c) => c.id === draft?.id));

  const preview = $derived.by(() => {
    if (!draft?.pattern || !trial) return trial;
    try {
      return draft.is_regex
        ? trial.replace(new RegExp(draft.pattern, 'gu'), draft.replacement)
        : trial.replaceAll(draft.pattern, () => draft?.replacement ?? '');
    } catch {
      return null;
    }
  });

  async function save(item: TextCleaner | RpTextCleaner) {
    busy = true;
    try {
      data.cleaners.value = upsert(data.cleaners.value, (await api.rp.saveCleaner(item as RpTextCleaner)) as TextCleaner);
      draft = null;
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      busy = false;
    }
  }

  async function move(stage: TextCleaner[], from: number, to: number) {
    const list = [...stage];
    list.splice(to, 0, ...list.splice(from, 1));
    const changed = list.map((c, order) => ({ ...c, order })).filter((c) => stage.find((s) => s.id === c.id)?.order !== c.order);
    busy = true;
    try {
      for (const item of await Promise.all(changed.map((c) => api.saveCleaner(c)))) data.cleaners.value = upsert(data.cleaners.value, item);
    } catch (e) {
      ui.toast(errorText(e), 'danger');
      void data.cleaners.load();
    } finally {
      busy = false;
    }
  }

  async function remove(item: TextCleaner) {
    if (busy) return;
    const { ok } = await ui.ask({
      title: `删除清洗规则「${item.name}」？`,
      body: '删除后无法恢复，相关预处理/后处理将不再执行这条规则。',
      okLabel: '删除',
      danger: true,
    });
    if (!ok || busy) return;
    busy = true;
    try {
      await api.deleteCleaner(item.id);
      data.cleaners.value = data.cleaners.value.filter((c) => c.id !== item.id);
      draft = null;
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      busy = false;
    }
  }
</script>

{#if !data.cleaners.loaded}
  {#if data.cleaners.error}<State title="文本清洗规则加载失败" text={data.cleaners.error} retry={() => data.cleaners.load()} />{:else}<State loading />{/if}
{:else}
  <button class="btn btn-primary mb-3 h-7 gap-1 px-2.5 text-xs" onclick={() => (draft = newCleaner(data.cleaners.value.length))}><Plus size={12} />添加清洗规则</button>
  {#each STAGES as stage (stage.value)}
    {const list = $derived(sorted.filter((c) => (c.stage as string) === stage.value))}
    {const entries = $derived(buildEntries(list, stage.value))}
    {#if stage.value === 'pre_match' || stage.value === 'post_model' || list.length > 0}
    <section class="mb-4">
      <div class="mb-1.5 flex items-center gap-1.5">
        <h3 class="text-xs font-semibold text-ink-2">{stage.label}</h3>
        {#if stage.value === 'pre_match'}<InfoTip text={stage.hint} label="{stage.label}说明" />{/if}
      </div>
      <ul class="divide-y divide-line rounded-lg border border-line bg-panel">
        {#each entries as entry, __i (uniqueKey(entry.kind === 'single' ? entry.item.id : entry.key, __i))}
          {#if entry.kind === 'single'}
            {const item = $derived(entry.item)}
            {const i = $derived(entry.index)}
            <li class="flex items-center gap-1.5 px-2.5 py-1">
              <span class="shrink-0 rounded-md px-1.5 py-0.5 text-[10px] font-medium whitespace-nowrap {stageBadgeClass(stage.value)}">{formatCleanerStage(stage.value)}</span>
              <button class="min-w-0 flex-1 py-1 text-left text-xs {item.enabled ? '' : 'opacity-55'}" onclick={() => (draft = $state.snapshot(item))}>
                <span class="block truncate font-medium text-ink">{item.name}</span>
                {#if !item.name.includes(item.pattern)}
                  <span class="block truncate font-mono text-[11px] text-ink-3">{item.pattern} → {item.replacement || '（删除）'}</span>
                {/if}
              </button>
              <button class="btn btn-quiet btn-icon size-6 max-md:size-9 pointer-coarse:size-9" aria-label="上移 {item.name}" disabled={busy || i === 0} onclick={() => move(list, i, i - 1)}><ArrowUp size={12} /></button>
              <button class="btn btn-quiet btn-icon size-6 max-md:size-9 pointer-coarse:size-9" aria-label="下移 {item.name}" disabled={busy || i === list.length - 1} onclick={() => move(list, i, i + 1)}><ArrowDown size={12} /></button>
              <Switch checked={item.enabled} disabled={busy} label="启用 {item.name}" onchange={(enabled) => save({ ...$state.snapshot(item), enabled })} />
            </li>
          {:else}
            {const expanded = $derived(expandedGroups.has(entry.key))}
            {const groupItems = $derived(entry.items.map((x) => x.item))}
            {const allOn = $derived(groupItems.every((x) => x.enabled))}
            {const enabledCount = $derived(groupItems.filter((x) => x.enabled).length)}
            {const example = $derived(groupExample(groupItems))}
            <li>
              <div class="flex items-center gap-1.5 px-2.5 py-1.5">
                <button
                  type="button"
                  class="flex min-w-0 flex-1 items-center gap-1.5 text-left text-xs {enabledCount === 0 ? 'opacity-55' : ''}"
                  aria-expanded={expanded}
                  onclick={() => toggleGroupExpand(entry.key)}
                >
                  <ChevronRight size={13} class="shrink-0 text-ink-3 transition-transform {expanded ? 'rotate-90' : ''}" />
                  <span class="min-w-0 flex-1">
                    <span class="block truncate font-medium text-ink">{entry.title}</span>
                    <span class="block text-[11px] text-ink-3">已启用 {enabledCount} / {groupItems.length} 项{#if example} · {example}{/if} · {expanded ? '收起明细' : '展开查看明细'}</span>
                  </span>
                </button>
                <Switch
                  checked={allOn}
                  disabled={busy}
                  label="启用 {entry.title}"
                  onchange={(enabled) => void toggleGroupEnabled(groupItems, enabled)}
                />
              </div>
              {#if expanded}
                <ul class="border-t border-line bg-sunken/40 pl-5">
                  {#each entry.items as sub, __i (uniqueKey(sub.item.id, __i))}
                    <li class="flex items-center gap-1 border-b border-line pr-2 last:border-b-0">
                      <button class="min-w-0 flex-1 py-1.5 text-left text-xs {sub.item.enabled ? '' : 'opacity-55'}" onclick={() => (draft = $state.snapshot(sub.item))}>
                        <span class="truncate">{sub.item.name}</span>
                        <span class="ml-1.5 font-mono text-[11px] text-ink-3">{sub.item.pattern} → {sub.item.replacement || '（删除）'}</span>
                      </button>
                      <button class="btn btn-quiet btn-icon size-6 max-md:size-9 pointer-coarse:size-9" aria-label="上移 {sub.item.name}" disabled={busy || sub.index === 0} onclick={() => move(list, sub.index, sub.index - 1)}><ArrowUp size={12} /></button>
                      <button class="btn btn-quiet btn-icon size-6 max-md:size-9 pointer-coarse:size-9" aria-label="下移 {sub.item.name}" disabled={busy || sub.index === list.length - 1} onclick={() => move(list, sub.index, sub.index + 1)}><ArrowDown size={12} /></button>
                      <Switch checked={sub.item.enabled} disabled={busy} label="启用 {sub.item.name}" onchange={(enabled) => save({ ...$state.snapshot(sub.item), enabled })} />
                    </li>
                  {/each}
                </ul>
              {/if}
            </li>
          {/if}
        {:else}<li class="px-3 py-3 text-xs text-ink-3">暂无规则</li>{/each}
      </ul>
    </section>
    {/if}
  {/each}
{/if}

{#if draft}
  {const item = $derived(draft)}
  <Modal title={existing ? '编辑清洗规则' : '添加清洗规则'} width={520} locked={busy} onclose={() => (draft = null)}>
    <div class="flex flex-col gap-4">
      <div class="grid gap-3 md:grid-cols-2">
        <Field label="名称"><input class="field" bind:value={item.name} placeholder="例如：去掉零宽字符" /></Field>
        <Field label="什么时候清洗">
          <Select
            class="w-full"
            title="什么时候清洗"
            value={item.stage}
            options={STAGES}
            onchange={(v) => (item.stage = v as TextCleanerStage)}
          />
        </Field>
      </div>
      <Field label="查找"><input class="field font-mono" bind:value={item.pattern} spellcheck="false" /></Field>
      <Field label="替换成"><input class="field font-mono" bind:value={item.replacement} spellcheck="false" placeholder="留空表示删除" /></Field>
      <label class="flex items-center gap-2 text-xs"><input type="checkbox" bind:checked={item.is_regex} />按高级匹配模式查找</label>
      <Field label="效果预览"><input class="field h-7 px-2 text-xs" bind:value={trial} placeholder="输入示例文字" /></Field>
      {#if preview === null}<p class="text-xs text-danger-text">这个高级匹配模式写得不对</p>{:else if trial}<p class="read rounded-lg bg-sunken px-2.5 py-1.5 text-xs">{preview || '（全部删除了）'}</p>{/if}
    </div>
    {#snippet footer()}
      {#if existing}<button class="btn btn-quiet mr-auto text-danger-text" disabled={busy} onclick={() => remove($state.snapshot(item))}>删除</button>{/if}
      <button class="btn" disabled={busy} onclick={() => (draft = null)}>取消</button>
      <button class="btn btn-primary" disabled={busy || !item.name.trim() || !item.pattern || (item.is_regex && preview === null)} onclick={() => save($state.snapshot(item))}>保存</button>
    {/snippet}
  </Modal>
{/if}
