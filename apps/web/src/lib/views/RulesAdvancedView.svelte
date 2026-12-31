<script lang="ts">
  import { untrack } from 'svelte';
  import ArrowLeft from 'lucide-svelte/icons/arrow-left';
  import Download from 'lucide-svelte/icons/download';
  import FlaskConical from 'lucide-svelte/icons/flask-conical';
  import LayoutTemplate from 'lucide-svelte/icons/layout-template';
  import Plus from 'lucide-svelte/icons/plus';
  import Upload from 'lucide-svelte/icons/upload';
  import { saveJson } from '$lib/actions';
  import { api, errorText } from '$lib/api';
  import CleanersPane from '$lib/components/rules/CleanersPane.svelte';
  import LorePane from '$lib/components/rules/LorePane.svelte';
  import PresetsPane from '$lib/components/rules/PresetsPane.svelte';
  import TestPanel from '$lib/components/rules/TestPanel.svelte';
  import { parsePresets } from '$lib/components/rules/factory';
  import { data } from '$lib/stores/data.svelte';
  import { upsert } from '$lib/stores/resource.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import { workspace } from '$lib/stores/workspace.svelte';
  import type { RulePreset, RuleScope } from '$lib/types';

  type Section = 'presets' | 'lore' | 'cleaners' | 'test';
  const SCOPES: { value: RuleScope; label: string }[] = [
    { value: 'browse_control', label: '逛吧显示' },
    { value: 'interest_radar', label: '兴趣雷达' },
    { value: 'forum_patrol', label: '吧务巡检' },
  ];
  const SECTIONS: { value: Section; label: string }[] = [
    { value: 'presets', label: '策略方案' },
    { value: 'lore', label: '吧规词库' },
    { value: 'cleaners', label: '文本清洗' },
  ];

  let scope = $state<RuleScope>('forum_patrol');
  let section = $state<Section>('presets');
  let draft = $state<RulePreset | null>(null);
  let width = $state(0);
  let fileInput: HTMLInputElement;
  let initialPresetId = $state<string | null>(null);
  let initialPackId = $state<string | null>(null);
  let focusFid = $state<number | null>(null);
  let templatesSeq = $state(0);
  let createSeq = $state(0);

  const wide = $derived(width >= 1060);

  $effect(() => {
    data.presets.ensure();
    data.forums.ensure();
  });

  $effect(() => {
    const focus = ui.rulesAdvancedFocus;
    if (!focus) return;
    untrack(() => {
      if (focus.scope) scope = focus.scope;
      if (focus.section) section = focus.section;
      if (focus.presetId !== undefined) initialPresetId = focus.presetId ?? null;
      if (focus.packId !== undefined) initialPackId = focus.packId ?? null;
      if (focus.fid !== undefined) focusFid = focus.fid ?? null;
      ui.rulesAdvancedFocus = null;
    });
  });

  $effect(() => {
    if (wide && section === 'test') section = 'presets';
  });

  $effect(() => {
    if (data.sampleSeq && !wide) section = 'test';
  });

  async function exportAll() {
    await data.presets.ensure();
    const list = data.presets.value.filter((p) => p.scope === scope);
    if (!list.length) {
      ui.toast('当前场景暂无可导出的方案', 'info');
      return;
    }
    saveJson(`tieba-prime-${scope}-presets.json`, list);
    ui.toast(`已导出 ${list.length} 套方案`, 'success');
  }

  async function importFiles(event: Event) {
    const input = event.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    input.value = '';
    if (!file) return;
    let parsed: RulePreset[];
    try {
      parsed = parsePresets(await file.text());
    } catch {
      ui.toast('文件内容格式不正确，请选择导出的 JSON 文件', 'danger');
      return;
    }
    if (!parsed.length) {
      ui.toast('未找到可导入的策略方案', 'info');
      return;
    }
    try {
      let last: RulePreset | null = null;
      for (const item of parsed) {
        const saved = await api.savePreset(item);
        data.presets.value = upsert(data.presets.value, saved);
        last = saved;
      }
      if (last) {
        scope = last.scope;
        section = 'presets';
        draft = $state.snapshot(last);
      }
      ui.toast(`已导入 ${parsed.length} 套方案（默认未启用）`, 'success');
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    }
  }

  function goBack() {
    if (!workspace.back()) {
      workspace.openPage('rules');
    }
  }
</script>

<div class="flex h-full flex-col overflow-hidden" bind:clientWidth={width} data-testid="rules-advanced-view">
  <!-- 顶栏单行工具条（高密度小控件） -->
  <header class="flex shrink-0 flex-wrap items-center gap-1.5 border-b border-line bg-panel px-3 py-1.5">
    <button
      type="button"
      class="btn btn-quiet h-7 gap-1 px-2 text-xs text-ink-2 max-md:hidden"
      data-testid="rules-advanced-back"
      onclick={goBack}
    >
      <ArrowLeft size={13} />
      <span>返回</span>
    </button>

    <span class="hidden h-4 w-px bg-line md:inline-block" aria-hidden="true"></span>

    <div class="inline-flex rounded-lg border border-line bg-sunken/70 p-0.5" role="radiogroup" aria-label="规则场景">
      {#each SCOPES as item (item.value)}
        <button
          type="button"
          role="radio"
          aria-checked={scope === item.value}
          class="h-6 rounded-md px-2 text-xs transition-colors max-md:min-h-9 pointer-coarse:min-h-9 {scope === item.value
            ? 'bg-panel font-medium text-ink shadow-xs'
            : 'text-ink-3 hover:text-ink'}"
          onclick={async () => {
            if (scope === item.value) return;
            if (draft) {
              const saved = data.presets.value.find((p) => p.id === draft?.id);
              const isDirty = saved ? JSON.stringify(saved) !== JSON.stringify(draft) : true;
              if (isDirty) {
                const { ok } = await ui.ask({
                  title: '放弃未保存的规则修改？',
                  body: `切换场景到「${item.label}」将丢弃当前正在编辑的规则草稿。`,
                  okLabel: '放弃并切换',
                  danger: true,
                });
                if (!ok) return;
              }
            }
            scope = item.value;
            initialPresetId = null;
          }}
        >
          {item.label}
        </button>
      {/each}
    </div>

    <div class="ml-auto flex flex-wrap items-center gap-1">
      <button
        type="button"
        class="btn h-7 gap-1 px-2 text-xs max-md:min-h-9 pointer-coarse:min-h-9"
        onclick={() => {
          section = 'presets';
          templatesSeq += 1;
        }}
      >
        <LayoutTemplate size={12} />模板
      </button>
      <button
        type="button"
        class="btn h-7 gap-1 px-2 text-xs max-md:min-h-9 pointer-coarse:min-h-9"
        onclick={() => {
          section = 'presets';
          createSeq += 1;
        }}
      >
        <Plus size={12} />新建
      </button>
      <button type="button" class="btn h-7 gap-1 px-2 text-xs max-md:min-h-9 pointer-coarse:min-h-9" onclick={() => void exportAll()}>
        <Download size={12} />导出
      </button>
      <button type="button" class="btn h-7 gap-1 px-2 text-xs max-md:min-h-9 pointer-coarse:min-h-9" onclick={() => fileInput.click()}>
        <Upload size={12} />导入
      </button>
      <input bind:this={fileInput} type="file" accept="application/json,.json" class="hidden" onchange={importFiles} />
    </div>
  </header>

  <!-- 紧凑分段切换条 -->
  <div class="flex shrink-0 items-center gap-1 border-b border-line bg-sunken/30 px-3 py-1" role="tablist" aria-label="高级编辑分区">
    {#each SECTIONS as item (item.value)}
      <button
        type="button"
        role="tab"
        aria-selected={section === item.value}
        class="h-7 rounded-md px-2.5 text-xs transition-colors max-md:min-h-9 pointer-coarse:min-h-9 {section === item.value
          ? 'bg-panel font-medium text-ink shadow-xs'
          : 'text-ink-3 hover:text-ink'}"
        onclick={() => (section = item.value)}
      >
        {item.label}
      </button>
    {/each}
    {#if !wide}
      <button
        type="button"
        role="tab"
        aria-selected={section === 'test'}
        class="ml-auto inline-flex h-7 items-center gap-1 rounded-md px-2.5 text-xs transition-colors max-md:min-h-9 pointer-coarse:min-h-9 {section === 'test'
          ? 'bg-panel font-medium text-ink shadow-xs'
          : 'text-ink-3 hover:text-ink'}"
        onclick={() => (section = 'test')}
      >
        <FlaskConical size={12} />单条试跑
      </button>
    {/if}
  </div>

  <!-- 主工作区 + 宽屏固定 340px 紧凑试跑侧栏 -->
  <div class="flex min-h-0 flex-1 overflow-hidden">
    <div class="min-w-0 flex-1 overflow-y-auto px-3.5 py-3">
      {#if section === 'presets'}
        <PresetsPane
          {scope}
          bind:draft
          {initialPresetId}
          externalTemplatesSeq={templatesSeq}
          externalCreateSeq={createSeq}
          onTemplatesConsumed={() => (templatesSeq = 0)}
          onCreateConsumed={() => (createSeq = 0)}
        />
      {:else if section === 'lore'}
        <LorePane {initialPackId} fid={focusFid} />
      {:else if section === 'cleaners'}
        <CleanersPane />
      {:else if section === 'test'}
        <TestPanel preset={draft} />
      {/if}
    </div>

    {#if wide}
      <aside class="w-[340px] shrink-0 overflow-y-auto border-l border-line bg-panel/40 p-3">
        <TestPanel preset={draft} />
      </aside>
    {/if}
  </div>
</div>
