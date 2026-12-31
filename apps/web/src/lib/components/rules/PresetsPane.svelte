<script lang="ts">
  import { untrack } from 'svelte';
  import { uniqueKey } from '$lib/utils/dedupe';
  import Copy from 'lucide-svelte/icons/copy';
  import Download from 'lucide-svelte/icons/download';
  import Ellipsis from 'lucide-svelte/icons/ellipsis';
  import LayoutTemplate from 'lucide-svelte/icons/layout-template';
  import Plus from 'lucide-svelte/icons/plus';
  import Trash2 from 'lucide-svelte/icons/trash-2';
  import { saveJson } from '$lib/actions';
  import { api, errorText } from '$lib/api';
  import { data } from '$lib/stores/data.svelte';
  import { upsert } from '$lib/stores/resource.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import type { RulePreset, RuleScope } from '$lib/types';
  import { newId } from '$lib/utils/format';
  import Badge from '../ui/Badge.svelte';
  import InfoTip from '../ui/InfoTip.svelte';
  import { openMenu } from '../ui/Menu.svelte';
  import State from '../ui/State.svelte';
  import Switch from '../ui/Switch.svelte';
  import { newPreset } from './factory';
  import PresetEditor from './PresetEditor.svelte';
  import ReplayDiffPanel from './ReplayDiffPanel.svelte';
  import TemplatesModal from './TemplatesModal.svelte';

  let {
    scope,
    draft = $bindable(),
    initialPresetId = null,
    externalTemplatesSeq = 0,
    externalCreateSeq = 0,
    onTemplatesConsumed,
    onCreateConsumed,
  }: {
    scope: RuleScope;
    draft: RulePreset | null;
    initialPresetId?: string | null;
    externalTemplatesSeq?: number;
    externalCreateSeq?: number;
    onTemplatesConsumed?: () => void;
    onCreateConsumed?: () => void;
  } = $props();
  let busy = $state(false);
  let templatesOpen = $state(false);

  $effect(() => data.presets.ensure());
  const list = $derived(data.presets.value.filter((p) => p.scope === scope));
  const saved = $derived(draft ? data.presets.value.find((p) => p.id === draft?.id) : undefined);
  const dirty = $derived(!!draft && (!saved || JSON.stringify(draft) !== JSON.stringify(saved)));

  $effect(() => {
    void [scope, data.presets.loaded, initialPresetId];
    untrack(() => {
      if (initialPresetId) {
        const hit = list.find((p) => p.id === initialPresetId);
        if (hit && draft?.id !== hit.id) {
          draft = $state.snapshot(hit);
          return;
        }
      }
      if (draft?.scope !== scope) draft = list[0] ? $state.snapshot(list[0]) : null;
    });
  });

  $effect(() => {
    if (externalTemplatesSeq > 0) {
      templatesOpen = true;
      onTemplatesConsumed?.();
    }
  });

  $effect(() => {
    if (externalCreateSeq > 0) {
      draft = newPreset(scope);
      onCreateConsumed?.();
      queueMicrotask(() => {
        const input = document.querySelector<HTMLInputElement>('input[placeholder*="规则"], input[aria-label*="规则名"], input[placeholder*="如："], main input[type="text"]');
        input?.focus();
      });
    }
  });

  async function select(preset: RulePreset) {
    if (preset.id === draft?.id) return;
    if (dirty) {
      const { ok } = await ui.ask({ title: '放弃未保存的修改？', body: `「${draft?.name}」有改动还没保存。`, okLabel: '放弃修改', danger: true });
      if (!ok) return;
    }
    draft = $state.snapshot(preset);
  }

  async function save(preset: RulePreset): Promise<boolean> {
    busy = true;
    try {
      const result = await api.savePreset({ ...preset, updated_at: new Date().toISOString() });
      data.presets.value = upsert(data.presets.value, result);
      if (draft?.id === preset.id) draft = $state.snapshot(result);
      return true;
    } catch (e) {
      ui.toast(errorText(e), 'danger');
      return false;
    } finally {
      busy = false;
    }
  }

  async function goLive(preset: RulePreset) {
    const { ok } = await ui.ask({
      title: '确认关闭演练模式？',
      body: `关闭「${preset.name}」的演练模式后，把握足够高的内容会被自动删除或封禁。建议先看几天待审箱，确认判断准确。`,
      okLabel: '确认关闭并启用自动处置',
      danger: true,
    });
    if (ok && draft) draft.dry_run = false;
  }

  /** 列表上的开关只改启停，不会顺带保存编辑中的内容 */
  async function toggleEnabled(preset: RulePreset, enabled: boolean) {
    const editing = draft?.id === preset.id ? draft : null;
    try {
      const result = await api.savePreset({ ...$state.snapshot(preset), enabled, updated_at: new Date().toISOString() });
      data.presets.value = upsert(data.presets.value, result);
      if (editing) Object.assign(editing, { enabled: result.enabled, updated_at: result.updated_at });
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    }
  }

  async function remove(preset: RulePreset) {
    const { ok } = await ui.ask({ title: `删除「${preset.name}」？`, body: '删除后不能恢复，可以先导出备份。', okLabel: '删除方案', danger: true });
    if (!ok) return;
    try {
      if (data.presets.value.some((p) => p.id === preset.id)) await api.deletePreset(preset.id);
      data.presets.value = data.presets.value.filter((p) => p.id !== preset.id);
      draft = list[0] ? $state.snapshot(list[0]) : null;
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    }
  }
</script>

{#if !data.presets.loaded}
  {#if data.presets.error}<State title="策略方案加载失败" text={data.presets.error} retry={() => data.presets.load()} />{:else}<State loading />{/if}
{:else}
  <div class="mb-1.5 flex flex-wrap items-baseline justify-between gap-2">
    <h3 class="text-xs font-semibold text-ink-2">方案列表</h3>
    {#if list.length}<span class="text-[11px] text-ink-3 tabular-nums">共 {list.length} 个，启用 {list.filter((p) => p.enabled).length} 个</span>{/if}
  </div>
  <ul class="mb-2.5 flex flex-col gap-1">
    {#each list as preset, __i (uniqueKey(preset.id, __i))}
      {const active = $derived(preset.id === draft?.id)}
      <li class="flex items-center gap-2 rounded-lg border pr-2.5 transition-colors {active ? 'border-accent bg-accent-soft' : 'border-line bg-panel hover:border-line-strong'}">
        <button class="min-w-0 flex-1 py-1.5 pl-2.5 text-left text-xs" aria-current={active} onclick={() => select(preset)}>
          <span class="flex items-center gap-1.5"><span class="truncate font-medium {preset.enabled ? 'text-ink' : 'text-ink-2'}">{preset.name}</span>{#if preset.dry_run && scope === 'forum_patrol'}<Badge tone="warn">演练</Badge>{/if}</span>
          {#if preset.description}<span class="block truncate text-[11px] text-ink-3">{preset.description}</span>{/if}
        </button>
        <Switch checked={preset.enabled} label="启用 {preset.name}" onchange={(on) => toggleEnabled(preset, on)} />
      </li>
    {/each}
  </ul>
  <div class="mb-4 flex flex-wrap gap-1.5">
    <button class="btn h-7 gap-1 px-2.5 text-xs" onclick={() => (draft = newPreset(scope))}><Plus size={12} />新建方案</button>
    <button
      class="btn h-7 gap-1 px-2.5 text-xs"
      data-testid="open-templates-btn"
      onclick={() => (templatesOpen = true)}
    >
      <LayoutTemplate size={12} />从场景模板创建
    </button>
  </div>

  {#if draft}
    {const current = $derived(draft)}
    <div class="border-t border-line pt-6">
      <PresetEditor bind:draft />
      <ReplayDiffPanel draft={current} baseline={saved ?? null} />
      <!-- 有改动时才吸底，上沿留一段渐隐，不会把正在看的内容硬切掉一半 -->
      <div
        class="mt-8 flex flex-wrap items-center gap-2 border-t border-line bg-panel py-3 {dirty
          ? 'sticky bottom-0 z-10 before:pointer-events-none before:absolute before:inset-x-0 before:-top-7 before:h-7 before:bg-linear-to-t before:from-panel before:to-transparent'
          : ''}"
      >
        {#if scope === 'forum_patrol'}
          <span class="mr-auto flex items-center gap-2 text-sm">
            <Switch checked={current.dry_run} label="演练模式" onchange={(on) => (on ? (current.dry_run = true) : void goLive(current))} />演练模式
            <InfoTip variant="warn" text="开启时只记录判断结果，不实际删帖或封禁；关闭前会再次确认" label="演练模式提醒" />
          </span>
        {:else}<span class="mr-auto text-sm text-ink-3">{dirty ? '有未保存的修改' : ''}</span>{/if}
        <button
          class="btn btn-quiet btn-icon"
          aria-label="方案的更多操作"
          onclick={(e) =>
            openMenu(e, [
              { label: '复制一份', icon: Copy, run: () => (draft = { ...$state.snapshot(current), id: newId(), name: `${current.name} 副本`, enabled: false }) },
              { label: '导出', icon: Download, run: () => saveJson(`${current.name}.json`, $state.snapshot(current)) },
              { label: '删除', icon: Trash2, danger: true, separated: true, run: () => void remove(current) },
            ])}><Ellipsis size={16} /></button
        >
        {#if dirty && saved}{const original = $derived(saved)}<button class="btn" disabled={busy} onclick={() => (draft = $state.snapshot(original))}>还原</button>{/if}
        <button
          class="btn btn-primary"
          disabled={busy || !dirty || !current.name.trim()}
          onclick={async () => {
            if (await save($state.snapshot(current))) ui.toast('方案已保存', 'success');
          }}>{busy ? '正在保存…' : dirty ? '保存方案' : '已保存'}</button
        >
      </div>
    </div>
  {:else if !list.length}
    <State compact title="暂无方案" />
  {/if}
{/if}

{#if templatesOpen}
  <TemplatesModal
    onclose={() => (templatesOpen = false)}
    onapplied={(preset) => {
      templatesOpen = false;
      draft = $state.snapshot(preset);
    }}
  />
{/if}
