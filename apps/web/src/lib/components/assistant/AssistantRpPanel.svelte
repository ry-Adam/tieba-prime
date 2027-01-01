<script lang="ts">
  import { untrack } from 'svelte';
  import Download from 'lucide-svelte/icons/download';
  import Camera from 'lucide-svelte/icons/camera';
  import ChevronRight from 'lucide-svelte/icons/chevron-right';
  import Loader2 from 'lucide-svelte/icons/loader-2';
  import Play from 'lucide-svelte/icons/play';
  import Plus from 'lucide-svelte/icons/plus';
  import RefreshCw from 'lucide-svelte/icons/refresh-cw';
  import Trash2 from 'lucide-svelte/icons/trash-2';
  import Upload from 'lucide-svelte/icons/upload';
  import { api, errorText } from '$lib/api';
  import {
    readCharacterAvatar,
    type RpAuthorNote,
    type RpCharacterCard,
    type RpLorePackSummary,
    type RpPreset,
    type RpSamplerSettings,
    type RpTextCleaner,
    type RpUserPersona,
  } from '$lib/api/assistant-rp';
  import { assistantRp } from '$lib/stores/assistant-rp.svelte';
  import { assistant } from '$lib/stores/assistant.svelte';
  import { data } from '$lib/stores/data.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import type { JsonValue } from '$lib/types';
  import { resolveThinkingDisplay } from '$lib/utils/assistant-thinking';
  import { uniqueKey } from '$lib/utils/dedupe';
  import { newId, splitList } from '$lib/utils/format';
  import AssistantPermissionsEditor from '../ai/AssistantPermissionsEditor.svelte';
  import LorePackBrowser from '../ai/LorePackBrowser.svelte';
  import PromptStepList from '../ai/PromptStepList.svelte';
  import RegexCleanerList from '../ai/RegexCleanerList.svelte';
  import SearchableSelect from '../ai/SearchableSelect.svelte';
  import {
    characterAvatarUrl,
    characterOption,
    countPresetPermissionOverrides,
    presetContextEnabled,
    presetRpBuilderEnabled,
    presetWebSearchEnabled,
    presetToolsEnabled,
    readImportFile,
    sanitizeExportFilename,
    triggerBlobDownload,
    triggeredLoreBadge,
    triggerJsonDownload,
  } from '../ai/rp-display';
  import Field from '../ui/Field.svelte';
  import Switch from '../ui/Switch.svelte';

  type RpTab = 'characters' | 'presets' | 'lore' | 'preview';

  let {
    initialTab = 'characters',
    initialCharacterId,
    initialPackId,
    onClose,
    onAppliedGreeting,
  }: {
    initialTab?: RpTab;
    initialCharacterId?: string;
    initialPackId?: string;
    onClose?: () => void;
    onAppliedGreeting?: () => void;
  } = $props();

  let tab = $state<RpTab>(untrack(() => initialTab));
  let selectedCharId = $state<string | null>(null);
  let charDraft = $state<RpCharacterCard | null>(null);
  let charImportEl = $state<HTMLInputElement>();
  let charAvatarEl = $state<HTMLInputElement>();
  let charTagsText = $state('');
  let uploadingAvatar = $state(false);
  let exportingPng = $state(false);
  let applyingGreeting = $state(false);

  let editingPersonaId = $state<string | null>(null);
  let personaDraft = $state<RpUserPersona | null>(null);

  let selectedPresetId = $state<string | null>(null);
  let presetDraft = $state<RpPreset | null>(null);
  let presetImportEl = $state<HTMLInputElement>();
  let creatingPreset = $state(false);
  let newPresetName = $state('');

  let selectedPackId = $state<string | null>(untrack(() => initialPackId ?? null));
  let previewDraftText = $state('');
  let importing = $state(false);
  let updatingPack = $state(false);

  $effect(() => {
    void assistantRp.ensure();
    data.assistant.ensure();
  });

  const characterOptions = $derived(assistantRp.characters
    .toSorted((a, b) => Number(b.id === 'builtin-assistant') - Number(a.id === 'builtin-assistant') ||
      a.name.localeCompare(b.name, 'zh-CN'))
    .map((card) => characterOption(card, card.id === assistantRp.activeCharacter?.id ? '当前' :
      card.id === assistantRp.globalCharacterId ? '默认' : undefined)));
  const presetOptions = $derived(assistantRp.presets.map((preset) => ({
    value: preset.id,
    label: preset.name,
    subtitle: preset.description,
    badge: preset.id === assistantRp.activePreset?.id ? '当前' : (preset.is_builtin ? '内置' : undefined),
  })));
  const packOptions = $derived(assistantRp.lorePacks.filter((pack) => pack.id !== '__ungrouped__').map((pack) => ({
    value: pack.id, label: pack.name, subtitle: pack.description, badge: `${pack.entry_count} 条`,
  })));
  const boundPack = $derived(assistantRp.lorePacks.find((pack) => pack.id === charDraft?.bound_lore_pack_ids?.[0]));
  const boundPreset = $derived(assistantRp.presets.find((preset) => preset.id === charDraft?.default_preset_id));
  const savedCharacter = $derived(assistantRp.characters.find((card) => card.id === selectedCharId));
  const avatarSrc = $derived(charDraft && characterAvatarUrl(charDraft));
  const presetCleaners = $derived(assistantRp.cleaners.filter((cleaner) =>
    cleaner.preset_id === selectedPresetId || presetDraft?.cleaner_ids?.includes(cleaner.id),
  ));

  $effect(() => {
    if (!selectedCharId && assistantRp.characters.length > 0) {
      const first = assistantRp.characters.find((card) => card.id === initialCharacterId) ??
        assistantRp.activeCharacter ?? assistantRp.characters[0];
      untrack(() => selectCharacter(first));
    }
  });

  $effect(() => {
    if (!selectedPresetId && assistantRp.presets.length > 0) {
      const first = assistantRp.activePreset ?? assistantRp.presets[0];
      untrack(() => pickPreset(first.id));
    }
  });

  $effect(() => {
    if (tab === 'preview' && !assistantRp.preview && !assistantRp.previewLoading &&
      !assistantRp.previewError && !assistantRp.sessionBusy) {
      const sid = assistant.sessionId;
      untrack(() => void assistantRp.fetchPreview(sid, previewDraftText));
    }
  });

  function cloneCharacter(card: RpCharacterCard): RpCharacterCard {
    return {
      ...card,
      alternate_greetings: [...(card.alternate_greetings ?? [])],
      tags: [...(card.tags ?? [])],
      bound_lore_pack_ids: [...(card.bound_lore_pack_ids ?? [])],
    };
  }

  function clonePreset(preset: RpPreset): RpPreset {
    return {
      ...preset,
      steps: (preset.steps ?? []).map((s, i) => ({ ...s, order: s.order ?? i })),
      author_note: preset.author_note
        ? { ...preset.author_note }
        : { content: '', depth: 4, role: 'system', enabled: false },
      sampler: preset.sampler ? { ...preset.sampler } : {},
      cleaners: preset.cleaners ? preset.cleaners.map((c) => ({ ...c })) : [],
      permissions: preset.permissions ? { ...preset.permissions } : {},
    };
  }

  function selectCharacter(card: RpCharacterCard) {
    selectedCharId = card.id;
    charDraft = cloneCharacter(card);
    charTagsText = charDraft.tags.join(', ');
  }

  function pickCharacter(id: string) {
    const card = assistantRp.characters.find((character) => character.id === id);
    if (card) selectCharacter(card);
  }

  function bindWorldbook(id: string) {
    if (!charDraft) return;
    const remaining = (charDraft.bound_lore_pack_ids ?? []).slice(1).filter((other) => other !== id);
    charDraft.bound_lore_pack_ids = id ? [id, ...remaining] : remaining;
  }

  async function handleAvatarPick(e: Event) {
    const input = e.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    input.value = '';
    if (!file || !charDraft || uploadingAvatar) return;
    const id = charDraft.id;
    uploadingAvatar = true;
    try {
      const url = await readCharacterAvatar(file);
      if (charDraft?.id === id) charDraft.avatar_data_url = url;
    } catch (error) {
      ui.toast(errorText(error), 'danger');
    } finally {
      uploadingAvatar = false;
    }
  }

  function startNewCharacter() {
    const id = newId();
    selectedCharId = id;
    charTagsText = '';
    charDraft = {
      id,
      name: '',
      description: '',
      personality: '',
      scenario: '',
      first_mes: '',
      alternate_greetings: [],
      mes_example: '',
      tags: [],
      is_default: false,
    };
  }

  async function saveCharDraft() {
    if (!charDraft || !charDraft.name.trim()) return;
    const saved = await assistantRp.saveCharacter({
      ...charDraft,
      name: charDraft.name.trim(),
      tags: splitList(charTagsText),
      default_preset_id: charDraft.default_preset_id ?? '',
      alternate_greetings: charDraft.alternate_greetings.map((g) => g.trim()).filter(Boolean),
    });
    if (saved) {
      selectCharacter(saved);
    }
  }

  function showImportWarnings(warnings: string[] | undefined) {
    if (!warnings?.length) return;
    const more = warnings.length > 3 ? `（另有 ${warnings.length - 3} 条）` : '';
    ui.toast(`${warnings.slice(0, 3).join('；')}${more}`, 'info');
  }

  async function handleCharacterImport(e: Event) {
    const el = e.currentTarget as HTMLInputElement;
    const file = el.files?.[0];
    el.value = '';
    if (!file || importing) return;
    importing = true;
    try {
      const res = await api.rp.importCharacterCard(file);
      await assistantRp.ensure(true);
      selectCharacter(assistantRp.characters.find((card) => card.id === res.card.id) ?? res.card);
      const extras: string[] = [];
      if (res.imported_lore_count > 0) extras.push(`世界书 ${res.imported_lore_count} 条`);
      if (res.imported_cleaner_count > 0) extras.push(`正则 ${res.imported_cleaner_count} 条`);
      ui.toast(
        extras.length ? `已导入「${res.card.name}」（含${extras.join('、')}）` : `已导入「${res.card.name}」`,
        'success',
      );
      showImportWarnings(res.warnings);
    } catch (err) {
      ui.toast(errorText(err), 'danger');
    } finally {
      importing = false;
    }
  }

  async function handleCharacterPngExport(card: RpCharacterCard) {
    if (exportingPng) return;
    exportingPng = true;
    try {
      const blob = await api.rp.exportCharacterPng(card.id);
      const filename = sanitizeExportFilename(card.name, 'character').replace(/\.json$/i, '').replace(/\.png$/i, '');
      triggerBlobDownload(`${filename}.png`, blob);
    } catch (error) {
      ui.toast(errorText(error), 'danger');
    } finally {
      exportingPng = false;
    }
  }

  async function handleCharacterExport(card: RpCharacterCard) {
    try {
      const data = await api.rp.exportCharacter(card.id);
      triggerJsonDownload(card.name || 'character', data);
      ui.toast('已导出', 'success');
    } catch (err) {
      ui.toast(errorText(err), 'danger');
    }
  }

  async function activateCharacter(card: RpCharacterCard, applyGreeting = false) {
    if (applyingGreeting) return;
    applyingGreeting = applyGreeting;
    try {
      if (!await assistantRp.switchCharacter(card.id)) return;
      if (applyGreeting && card.first_mes?.trim()) {
        if (await assistant.applyCharacterGreeting(card.id, 0)) onAppliedGreeting?.();
      } else {
        ui.toast(`已切换角色「${card.name}」`, 'success');
      }
    } finally {
      applyingGreeting = false;
    }
  }

  function startEditPersona(p: RpUserPersona | null) {
    if (p) {
      editingPersonaId = p.id;
      personaDraft = { ...p };
    } else {
      const id = newId();
      editingPersonaId = id;
      personaDraft = { id, name: '', description: '', is_default: false };
    }
  }

  async function savePersonaDraft() {
    if (!personaDraft || !personaDraft.name.trim()) return;
    const saved = await assistantRp.savePersona({
      ...personaDraft,
      name: personaDraft.name.trim(),
    });
    if (saved) {
      editingPersonaId = null;
      personaDraft = null;
    }
  }

  function pickPreset(id: string, activate = false) {
    const found = assistantRp.presets.find((p) => p.id === id);
    if (!found) return;
    selectedPresetId = found.id;
    presetDraft = clonePreset(found);
    if (activate) void assistantRp.selectSessionPreset(found.id);
  }

  async function createNewPreset() {
    const name = newPresetName.trim();
    if (!name) return;
    const saved = await assistantRp.savePreset({
      name,
      steps: presetDraft ? presetDraft.steps.map((s) => ({ ...s })) : [],
      author_note: { content: '', depth: 4, role: 'system', enabled: false },
      sampler: {},
    });
    if (saved) {
      selectedPresetId = saved.id;
      presetDraft = clonePreset(saved);
      void assistantRp.selectSessionPreset(saved.id);
      newPresetName = '';
      creatingPreset = false;
    }
  }

  async function savePresetDraft(silent = false) {
    if (!presetDraft) return false;
    const saved = await assistantRp.savePreset(presetDraft, silent);
    if (!saved) return false;
    if (selectedPresetId === saved.id) {
      presetDraft = clonePreset(saved);
    }
    return true;
  }

  async function handlePresetImport(e: Event) {
    const el = e.currentTarget as HTMLInputElement;
    const file = el.files?.[0];
    el.value = '';
    if (!file || importing) return;
    importing = true;
    try {
      const parsed = await readImportFile(file, { allowPng: false });
      const res = await api.rp.importPreset({
        name: file.name.replace(/\.json$/i, ''),
        json: parsed.json as JsonValue,
      });
      await assistantRp.ensure(true);
      selectedPresetId = res.preset.id;
      presetDraft = clonePreset(res.preset);
      void assistantRp.selectSessionPreset(res.preset.id);
      ui.toast(
        res.imported_cleaner_count > 0
          ? `已导入预设（含正则 ${res.imported_cleaner_count} 条）`
          : '已导入预设',
        'success',
      );
      showImportWarnings(res.warnings);
    } catch (err) {
      ui.toast(errorText(err), 'danger');
    } finally {
      importing = false;
    }
  }

  async function handlePresetExport() {
    if (!presetDraft) return;
    try {
      const data = await api.rp.exportPreset(presetDraft.id);
      triggerJsonDownload(presetDraft.name || 'preset', data);
      ui.toast('已导出', 'success');
    } catch (err) {
      ui.toast(errorText(err), 'danger');
    }
  }

  function updateAuthorNote(patch: Partial<RpAuthorNote>) {
    if (!presetDraft) return;
    const cur = presetDraft.author_note ?? { content: '', depth: 4, role: 'system', enabled: false };
    presetDraft.author_note = { ...cur, ...patch };
  }

  function updateSampler(key: keyof RpSamplerSettings, raw: string) {
    if (!presetDraft) return;
    const cur = { ...presetDraft.sampler };
    const trimmed = raw.trim();
    if (trimmed === '') {
      cur[key] = null;
    } else {
      const num = Number(trimmed);
      if (Number.isFinite(num)) cur[key] = num;
    }
    presetDraft.sampler = cur;
  }

  async function handleImportLorePack(file: File) {
    importing = true;
    try {
      const parsed = await readImportFile(file, { allowPng: false });
      const res = await api.rp.importLorePack({
        name: file.name.replace(/\.json$/i, ''),
        json: parsed.json as JsonValue,
      });
      await assistantRp.ensure(true);
      selectedPackId = res.meta.id;
      ui.toast(`已导入 ${res.entry_count} 条词条`, 'success');
    } catch (err) {
      ui.toast(errorText(err), 'danger');
    } finally {
      importing = false;
    }
  }

  async function handleExportLorePack(packId: string) {
    try {
      const data = await api.rp.exportLorePack(packId);
      const pack = assistantRp.lorePacks.find((p) => p.id === packId);
      triggerJsonDownload(pack?.name || packId, data);
      ui.toast('已导出', 'success');
    } catch (err) {
      ui.toast(errorText(err), 'danger');
    }
  }

  async function toggleMountPack(packId: string, mounted: boolean) {
    if (assistant.sending || assistantRp.sessionBusy) return;
    const cur = assistantRp.sessionState.mounted_lore_pack_ids ?? [];
    const next = mounted ? [...new Set([...cur, packId])] : cur.filter((id) => id !== packId);
    await assistantRp.updateSessionState({ mounted_lore_pack_ids: next });
  }

  async function handleUpdateLorePack(packId: string, patch: Partial<RpLorePackSummary>): Promise<boolean> {
    const pack = assistantRp.lorePacks.find((item) => item.id === packId);
    if (!pack || updatingPack) return false;
    updatingPack = true;
    try {
      const saved = await api.rp.updateLorePack(packId, { ...pack, ...patch });
      assistantRp.lorePacks = assistantRp.lorePacks.map((item) => item.id === packId ? { ...pack, ...saved } : item);
      return true;
    } catch (err) {
      ui.toast(errorText(err), 'danger');
      return false;
    } finally {
      updatingPack = false;
    }
  }

  async function savePresetCleaner(cleaner: RpTextCleaner) {
    if (!presetDraft) return false;
    const presetId = presetDraft.id;
    if (!await assistantRp.saveCleaner(cleaner) || presetDraft?.id !== presetId) return false;
    if (presetDraft.cleaner_ids?.includes(cleaner.id)) return true;
    const previous = presetDraft.cleaner_ids;
    presetDraft.cleaner_ids = [...(previous ?? []), cleaner.id];
    const saved = await savePresetDraft(true);
    if (!saved && presetDraft?.id === presetId) presetDraft.cleaner_ids = previous;
    return saved;
  }

  async function deletePresetCleaner(id: string) {
    if (!presetDraft) return false;
    const presetId = presetDraft.id;
    const shared = assistantRp.presets.some((preset) => preset.id !== presetId && preset.cleaner_ids?.includes(id));
    if (!shared && !await assistantRp.deleteCleaner(id)) return false;
    if (presetDraft?.id === presetId) {
      const previous = presetDraft.cleaner_ids;
      presetDraft.cleaner_ids = previous?.filter((cleanerId) => cleanerId !== id);
      const saved = await savePresetDraft(true);
      if (!saved && presetDraft?.id === presetId) presetDraft.cleaner_ids = previous;
      return saved;
    }
    return true;
  }

  const previewBudget = $derived.by(() => {
    const preview = assistantRp.preview;
    if (!preview) return null;
    if (preview.max_context && preview.max_context > 0) {
      return { label: '上下文预算', total: preview.total_estimated_tokens, limit: preview.max_context };
    }
    const packIds = new Set([...(assistantRp.activeCharacter?.bound_lore_pack_ids ?? []), ...assistantRp.sessionState.mounted_lore_pack_ids]);
    const limits = assistantRp.lorePacks.filter((pack) => packIds.has(pack.id) && pack.token_budget).map((pack) => pack.token_budget!);
    return {
      label: '世界书预算',
      total: preview.lore_tokens ?? preview.triggered_lore.reduce((sum, item) => sum + (item.estimated_tokens ?? 0), 0),
      limit: preview.lore_budget ?? preview.lore_token_budget ?? (limits.length ? Math.max(...limits) : 2048),
    };
  });

  const draftToolsOn = $derived(presetDraft ? presetToolsEnabled(presetDraft) : assistantRp.toolsEnabled);
  const draftContextOn = $derived(presetDraft ? presetContextEnabled(presetDraft) : assistantRp.contextEnabled);
  const draftHasRpBuilder = $derived(Boolean(presetDraft?.steps?.some((s) => s && s.marker === 'rpBuilder')));
  const draftRpBuilderOn = $derived(presetDraft ? presetRpBuilderEnabled(presetDraft) : false);
  const globalPermissions = $derived(data.assistant.value?.permissions ?? null);
  const presetPermOverrideCount = $derived(countPresetPermissionOverrides(presetDraft?.permissions));

  const TABS: Array<{ id: RpTab; label: string }> = [
    { id: 'characters', label: '角色卡' },
    { id: 'presets', label: '预设' },
    { id: 'lore', label: '世界书' },
    { id: 'preview', label: '预览' },
  ];

  const SAMPLER_FIELDS: Array<{ key: keyof RpSamplerSettings; label: string; step: string; placeholder: string }> = [
    { key: 'temperature', label: 'Temperature', step: '0.05', placeholder: '默认' },
    { key: 'top_p', label: 'Top P', step: '0.05', placeholder: '默认' },
    { key: 'top_k', label: 'Top K', step: '1', placeholder: '默认' },
    { key: 'min_p', label: 'Min P', step: '0.01', placeholder: '默认' },
    { key: 'presence_penalty', label: 'Presence Penalty', step: '0.05', placeholder: '默认' },
    { key: 'frequency_penalty', label: 'Frequency Penalty', step: '0.05', placeholder: '默认' },
    { key: 'max_tokens', label: 'Max Tokens', step: '64', placeholder: '默认' },
  ];
</script>

<div class="flex min-h-0 flex-1 flex-col" data-testid="assistant-rp-panel">
  <!-- 顶部切换栏 -->
  <div class="flex shrink-0 items-center gap-1 border-b border-line bg-surface px-3 py-2">
    <div class="grid min-w-0 flex-1 grid-cols-4 gap-1 rounded-lg bg-sunken p-0.5" role="tablist" aria-label="助手配置">
      {#each TABS as item (item.id)}
        <button
          type="button"
          role="tab"
          aria-selected={tab === item.id}
          class="min-h-9 rounded-md px-1.5 text-xs font-medium transition whitespace-nowrap {tab === item.id
            ? 'bg-surface text-ink shadow-xs'
            : 'text-ink-3 hover:text-ink'}"
          onclick={() => (tab = item.id)}
        >{item.label}</button>
      {/each}
    </div>
    {#if onClose}
      <button type="button" class="btn btn-quiet h-7 px-2 text-xs text-ink-3" onclick={onClose}>返回</button>
    {/if}
  </div>

  <div class="scroll-y min-h-0 flex-1 bg-sunken/40 px-3 py-3">
    {#if assistantRp.loading && !assistantRp.loaded}
      <div class="flex items-center justify-center gap-2 py-12 text-xs text-ink-3">
        <Loader2 size={14} class="animate-spin" />加载中…
      </div>
    {:else if assistantRp.error && !assistantRp.loaded}
      <div class="space-y-2 rounded-xl border border-line bg-sunken/40 p-4 text-center text-xs text-ink-2">
        <p>{assistantRp.error}</p>
        <button type="button" class="btn h-7 px-3 text-xs" onclick={() => void assistantRp.ensure(true)}>重试</button>
      </div>
    {:else if tab === 'characters'}
      <input
        bind:this={charImportEl}
        type="file"
        accept="*/*"
        class="sr-only"
        onchange={handleCharacterImport}
      />

      <input bind:this={charAvatarEl} type="file" accept="image/png,image/jpeg,image/webp,image/gif" class="sr-only" onchange={handleAvatarPick} />

      <div class="space-y-3">
        <SearchableSelect
          options={characterOptions}
          value={savedCharacter?.id ?? ''}
          placeholder="选择角色卡"
          searchPlaceholder="搜索角色卡…"
          emptyText="暂无角色卡"
          disabled={assistantRp.busy || importing}
          onchange={pickCharacter}
        />

        {#if charDraft}
          {#key charDraft.id}
          <section class="space-y-3 rounded-xl border border-line bg-surface p-3.5">
            <div class="flex items-start gap-3">
              <button
                type="button"
                class="group relative grid h-28 w-20 shrink-0 place-items-center overflow-hidden rounded-xl border border-line bg-sunken text-xl font-semibold text-ink-2 shadow-sm"
                aria-label="上传角色肖像"
                title="上传角色肖像"
                disabled={uploadingAvatar || assistantRp.busy}
                onclick={() => charAvatarEl?.click()}
              >
                {#if avatarSrc}
                  <img class="h-full w-full object-cover" src={avatarSrc} alt="" />
                {:else}
                  <span>{Array.from(charDraft.name.trim())[0] ?? '角'}</span>
                {/if}
                <span class="absolute right-1 bottom-1 grid size-6 place-items-center rounded-md border border-line bg-raised text-ink-2 shadow-xs">
                  <Camera size={12} />
                </span>
              </button>
              <div class="min-w-0 flex-1 space-y-2.5">
                <label class="block text-xs font-medium text-ink-2">
                  <span class="mb-1 block">名称</span>
                  <input class="field h-9 px-2.5 text-sm font-semibold" bind:value={charDraft.name} placeholder="角色名称" />
                </label>
                <label class="block text-xs text-ink-2">
                  <span class="mb-1 block">标签</span>
                  <input class="field h-8 px-2.5 text-xs" bind:value={charTagsText} placeholder="用逗号分隔" />
                </label>
              </div>
            </div>

            <div class="flex flex-wrap items-center gap-1.5 border-t border-line pt-2.5">
              <button type="button" class="btn min-h-[38px] gap-1 px-2 text-xs" disabled={assistantRp.busy || importing} onclick={startNewCharacter}><Plus size={12} />新建</button>
              <button type="button" class="btn min-h-[38px] gap-1 px-2 text-xs" disabled={importing} onclick={() => charImportEl?.click()}><Upload size={12} />导入</button>
              <button type="button" class="btn min-h-[38px] px-2 text-xs" disabled={!savedCharacter || exportingPng} onclick={() => savedCharacter && void handleCharacterPngExport(savedCharacter)}>导出 PNG</button>
              <button type="button" class="btn min-h-[38px] px-2 text-xs" disabled={!savedCharacter} onclick={() => savedCharacter && void handleCharacterExport(savedCharacter)}>导出 JSON</button>
              <button
                type="button"
                class="btn btn-quiet min-h-[38px] gap-1 px-2 text-xs text-danger-text"
                disabled={!savedCharacter || savedCharacter.id.startsWith('builtin-') || assistantRp.busy}
                onclick={async () => {
                  if (savedCharacter && await assistantRp.deleteCharacter(savedCharacter.id)) {
                    selectedCharId = null;
                    charDraft = null;
                  }
                }}
              >删除</button>
            </div>
          </section>

          <section class="@container space-y-2.5 rounded-xl border border-line bg-surface p-3.5">
            <h3 class="text-sm font-semibold text-ink">专属关联</h3>
            <div class="grid gap-2 @[338px]:grid-cols-2">
              <div class="min-w-0 space-y-1.5 rounded-lg border border-line bg-raised px-2.5 py-2">
                <div class="flex items-center justify-between gap-2">
                  <span class="text-xs font-medium text-ink-2">默认绑定预设</span>
                  <button type="button" class="btn btn-quiet h-7 px-1.5 text-xs" disabled={!boundPreset}
                    onclick={() => { if (boundPreset) { pickPreset(boundPreset.id); tab = 'presets'; } }}>去编辑</button>
                </div>
                <SearchableSelect
                  options={[{ value: '', label: '默认预设' }, ...presetOptions]}
                  value={charDraft.default_preset_id ?? ''}
                  placeholder="默认绑定预设"
                  searchPlaceholder="搜索预设…"
                  onchange={(id) => { if (charDraft) charDraft.default_preset_id = id; }}
                />
              </div>
              <div class="min-w-0 space-y-1.5 rounded-lg border border-line bg-raised px-2.5 py-2">
                <div class="flex items-center justify-between gap-2">
                  <span class="text-xs font-medium text-ink-2">内嵌世界书</span>
                  <button type="button" class="btn btn-quiet h-7 px-1.5 text-xs" disabled={!boundPack}
                    onclick={() => { if (boundPack) { selectedPackId = boundPack.id; tab = 'lore'; } }}>去管理</button>
                </div>
                <SearchableSelect
                  options={[{ value: '', label: '不关联' }, ...packOptions]}
                  value={charDraft.bound_lore_pack_ids?.[0] ?? ''}
                  placeholder="内嵌世界书"
                  searchPlaceholder="搜索世界书…"
                  onchange={bindWorldbook}
                />
              </div>
            </div>
          </section>

          <details class="group rounded-xl border border-line bg-surface" open>
            {@render cardHeading('核心设定')}
            <div class="space-y-2.5 border-t border-line p-3">
              <label class="block text-[11px] text-ink-2">
                <span class="mb-1 block">简介</span>
                <textarea class="field min-h-20 px-2.5 py-2 text-xs leading-relaxed" rows="3" bind:value={charDraft.description} placeholder="角色设定与背景"></textarea>
              </label>

              <div class="grid gap-2.5 sm:grid-cols-2">
                <label class="block text-[11px] text-ink-2">
                  <span class="mb-1 block">人设</span>
                  <textarea class="field min-h-16 px-2.5 py-1.5 text-xs leading-relaxed" rows="2" bind:value={charDraft.personality} placeholder="性格与说话特点"></textarea>
                </label>
                <label class="block text-[11px] text-ink-2">
                  <span class="mb-1 block">情境</span>
                  <textarea class="field min-h-16 px-2.5 py-1.5 text-xs leading-relaxed" rows="2" bind:value={charDraft.scenario} placeholder="当前场景设定"></textarea>
                </label>
              </div>
            </div>
          </details>
          <details class="group rounded-xl border border-line bg-surface" open>
            {@render cardHeading('开场白与备选开场白')}
            <div class="space-y-2.5 border-t border-line p-3">
              <label class="block text-[11px] text-ink-2">
                <span class="mb-1 block">开场白</span>
                <textarea class="field min-h-16 px-2.5 py-1.5 text-xs leading-relaxed" rows="2" bind:value={charDraft.first_mes} placeholder="新对话的第一条开场消息"></textarea>
              </label>

              <div class="space-y-1.5">
                <div class="flex items-center justify-between">
                  <span class="text-[11px] text-ink-2">备选开场白（{charDraft.alternate_greetings.length}）</span>
                  <button
                    type="button"
                    class="btn btn-quiet h-6 gap-1 px-1.5 text-[11px]"
                    onclick={() => charDraft && (charDraft.alternate_greetings = [...charDraft.alternate_greetings, ''])}
                  ><Plus size={11} />添加</button>
                </div>
                {#each charDraft.alternate_greetings as _g, gi (gi)}
                  <div class="flex items-start gap-1.5">
                    <textarea
                      class="field min-h-12 flex-1 px-2 py-1.5 text-xs"
                      rows="2"
                      bind:value={charDraft.alternate_greetings[gi]}
                      placeholder="备选开场白 #{gi + 1}"
                    ></textarea>
                    <button
                      type="button"
                      class="btn btn-quiet btn-icon size-7 shrink-0 text-ink-3 hover:text-danger-text"
                      aria-label="删除备选开场白"
                      onclick={() => charDraft && (charDraft.alternate_greetings = charDraft.alternate_greetings.filter((_, idx) => idx !== gi))}
                    ><Trash2 size={12} /></button>
                  </div>
                {/each}
              </div>
            </div>
          </details>
          <details class="group rounded-xl border border-line bg-surface">
            {@render cardHeading('对话示例与高级指令')}
            <div class="space-y-2.5 border-t border-line p-3">
              <label class="block text-[11px] text-ink-2">
                <span class="mb-1 block">对话示例</span>
                <textarea class="field min-h-16 px-2.5 py-1.5 font-mono text-xs leading-relaxed" rows="3" bind:value={charDraft.mes_example} placeholder="<START> 示例对话"></textarea>
              </label>

              <label class="block text-[11px] text-ink-2">
                <span class="mb-1 block">系统指令</span>
                <textarea class="field min-h-16 px-2.5 py-1.5 text-xs" rows="2" bind:value={charDraft.system_prompt}></textarea>
              </label>
              <label class="block text-[11px] text-ink-2">
                <span class="mb-1 block">历史后指令</span>
                <textarea class="field min-h-16 px-2.5 py-1.5 text-xs" rows="2" bind:value={charDraft.post_history_instructions}></textarea>
              </label>
              <label class="block text-[11px] text-ink-2">
                <span class="mb-1 block">创作者备注</span>
                <textarea class="field min-h-16 px-2.5 py-1.5 text-xs" rows="2" bind:value={charDraft.creator_notes}></textarea>
              </label>
            </div>
          </details>

          <div class="sticky bottom-0 z-10 flex flex-wrap justify-end gap-1.5 rounded-xl border border-line bg-surface p-2 shadow-sm">
            {#if savedCharacter}
              <button type="button" class="btn min-h-[38px] px-2 text-xs"
                disabled={assistant.sending || assistantRp.sessionBusy || applyingGreeting || savedCharacter.id === assistantRp.activeCharacter?.id}
                onclick={() => savedCharacter && void activateCharacter(savedCharacter)}>设为当前</button>
              {#if savedCharacter.first_mes?.trim()}
                <button type="button" class="btn min-h-[38px] gap-1 px-2 text-xs" disabled={assistant.sending || assistantRp.sessionBusy || applyingGreeting}
                  onclick={() => savedCharacter && void activateCharacter(savedCharacter, true)}><Play size={11} />应用开场白</button>
              {/if}
            {/if}
            <button type="button" class="btn btn-primary min-h-[38px] px-3 text-xs" disabled={assistantRp.busy || uploadingAvatar || !charDraft.name.trim()} onclick={() => void saveCharDraft()}>保存角色卡</button>
          </div>
          {/key}
        {:else}
          <div class="flex justify-end gap-1.5">
            <button type="button" class="btn min-h-[38px] px-2 text-xs" onclick={startNewCharacter}><Plus size={12} />新建</button>
            <button type="button" class="btn min-h-[38px] px-2 text-xs" disabled={importing} onclick={() => charImportEl?.click()}><Upload size={12} />导入</button>
          </div>
        {/if}

        <!-- 我的角色人设 -->
        <section class="space-y-2 rounded-xl border border-line bg-surface p-3">
          <div class="flex items-center gap-1.5">
            <span class="mr-auto text-xs font-semibold text-ink">我的角色人设</span>
            <button type="button" class="btn h-7 gap-1 px-2 text-xs" onclick={() => startEditPersona(null)}>
              <Plus size={12} />新建
            </button>
          </div>

          {#if assistantRp.personas.length === 0 && !personaDraft}
            <p class="py-2 text-center text-xs text-ink-3">默认使用当前登录账号昵称</p>
          {:else}
            <ul class="divide-y divide-line">
              {#each assistantRp.personas as p, i (uniqueKey(p.id, i))}
                {const active = $derived(assistantRp.activePersona?.id === p.id)}
                <li class="flex items-center gap-2 py-1.5">
                  <button
                    type="button"
                    class="flex min-w-0 flex-1 items-center gap-2 text-left text-xs"
                    onclick={() => void assistantRp.updateSessionState({ persona_id: p.id })}
                  >
                    <span class="truncate font-medium {active ? 'text-accent-text' : 'text-ink'}">{p.name}</span>
                    {#if active}
                      <span class="shrink-0 rounded bg-accent-soft px-1.5 py-0.5 text-[10px] text-accent-text">使用中</span>
                    {/if}
                    {#if p.description}
                      <span class="min-w-0 flex-1 truncate text-[11px] text-ink-3">{p.description}</span>
                    {/if}
                  </button>
                  <button
                    type="button"
                    class="btn btn-quiet h-6 px-2 text-[11px]"
                    onclick={() => startEditPersona(p)}
                  >编辑</button>
                </li>
              {/each}
            </ul>
          {/if}

          {#if personaDraft}
            <div class="space-y-2 border-t border-line pt-2.5">
              <input class="field h-8 px-2 text-xs" bind:value={personaDraft.name} placeholder="称呼 / 昵称" />
              <textarea class="field min-h-16 px-2.5 py-1.5 text-xs" rows="2" bind:value={personaDraft.description} placeholder="简短描述（可选）"></textarea>
              <div class="flex items-center gap-2">
                {#if editingPersonaId && assistantRp.personas.some((p) => p.id === editingPersonaId)}
                  <button
                    type="button"
                    class="btn btn-quiet mr-auto h-7 gap-1 px-2 text-xs text-danger-text"
                    onclick={async () => {
                      if (personaDraft && await assistantRp.deletePersona(personaDraft.id)) {
                        editingPersonaId = null;
                        personaDraft = null;
                      }
                    }}
                  ><Trash2 size={12} />删除</button>
                {/if}
                <button type="button" class="btn btn-quiet h-7 px-2.5 text-xs" onclick={() => { editingPersonaId = null; personaDraft = null; }}>取消</button>
                <button type="button" class="btn btn-primary h-7 px-3 text-xs" disabled={assistantRp.busy || !personaDraft.name.trim()} onclick={() => void savePersonaDraft()}>保存</button>
              </div>
            </div>
          {/if}
        </section>
      </div>
    {:else if tab === 'presets'}
      <input
        bind:this={presetImportEl}
        type="file"
        accept="*/*"
        class="sr-only"
        onchange={handlePresetImport}
      />

      <div class="space-y-3">
        <div class="flex flex-wrap items-center gap-1.5">
          <div class="min-w-36 flex-1">
            <SearchableSelect
              options={presetOptions}
              value={selectedPresetId ?? ''}
              placeholder="选择预设"
              searchPlaceholder="搜索预设…"
              emptyText="暂无预设"
              disabled={assistantRp.busy || importing}
              onchange={(id) => pickPreset(id, !assistant.sending && !assistantRp.sessionBusy)}
            />
          </div>
          <button type="button" class="btn h-8 gap-1 px-2 text-xs" onclick={() => (creatingPreset = !creatingPreset)}>
            <Plus size={12} />新建
          </button>
          <button type="button" class="btn h-8 gap-1 px-2 text-xs" disabled={importing} onclick={() => presetImportEl?.click()}>
            <Upload size={12} />导入
          </button>
          <button type="button" class="btn h-8 gap-1 px-2 text-xs" disabled={!presetDraft} onclick={() => void handlePresetExport()}>
            <Download size={12} />导出
          </button>
        </div>

        {#if creatingPreset}
          <form
            class="flex items-center gap-1.5 rounded-xl border border-line bg-sunken/40 p-2"
            onsubmit={(e) => {
              e.preventDefault();
              void createNewPreset();
            }}
          >
            <input class="field h-7 min-w-0 flex-1 px-2 text-xs" bind:value={newPresetName} placeholder="输入预设名称" />
            <button type="submit" class="btn btn-primary h-7 px-2.5 text-xs" disabled={!newPresetName.trim()}>创建</button>
            <button type="button" class="btn btn-quiet h-7 px-2 text-xs" onclick={() => (creatingPreset = false)}>取消</button>
          </form>
        {/if}

        {#if presetDraft}
          <section class="space-y-2.5 rounded-xl border border-line bg-surface p-3">
            <div class="flex flex-wrap items-center justify-between gap-2">
              <h3 class="text-sm font-semibold text-ink">提示词步骤管线</h3>
              <button type="button" class="btn btn-primary min-h-[38px] px-3 text-xs" disabled={assistantRp.busy} onclick={() => void savePresetDraft()}>保存预设</button>
            </div>
            <div class="flex flex-wrap gap-1.5 text-[11px]">
              <span class="rounded-full px-2 py-0.5 font-medium {draftContextOn ? 'bg-accent-soft text-accent-text' : 'bg-sunken text-ink-3'}">
                📄 贴吧上下文 · {draftContextOn ? '开' : '关'}
              </span>
              <span class="rounded-full px-2 py-0.5 font-medium {draftToolsOn ? 'bg-ok-soft text-ok-text' : 'bg-sunken text-ink-3'}">
                🔧 贴吧工具 · {draftToolsOn ? '开' : '关'}
              </span>
              <span class="rounded-full px-2 py-0.5 font-medium {draftHasRpBuilder && draftRpBuilderOn ? 'bg-accent-soft text-accent-text' : 'bg-sunken text-ink-3'}">
                ✨ 写卡工坊 · {draftHasRpBuilder && draftRpBuilderOn ? '开' : '关'}
              </span>
            </div>
            <Field label="思考过程显示">
              <select
                class="field w-full px-2.5 py-2 text-sm sm:max-w-xs"
                value={resolveThinkingDisplay(null, presetDraft)}
                disabled={assistantRp.busy}
                onchange={(event) => {
                  if (presetDraft) presetDraft.thinking_display = event.currentTarget.value;
                }}
              >
                <option value="hidden">隐藏（RP 推荐）</option>
                <option value="collapsed">折叠</option>
                <option value="expanded">流式展开</option>
              </select>
            </Field>
            <PromptStepList bind:steps={presetDraft.steps} disabled={assistantRp.busy} onchange={() => void savePresetDraft(true)} />
            <details class="group rounded-lg border border-line bg-surface">
              {@render cardHeading('作者附注')}
              <div class="space-y-2 border-t border-line px-3 py-2.5">
                <div class="flex items-center justify-between">
                  <span class="text-[11px] text-ink-2">启用附注</span>
                  <Switch
                    checked={Boolean(presetDraft.author_note?.enabled)}
                    label="启用作者附注"
                    onchange={(enabled) => updateAuthorNote({ enabled })}
                  />
                </div>
                <div class="grid grid-cols-2 gap-2">
                  <label class="block text-[11px] text-ink-2">
                    <span class="mb-1 block">深度 @D</span>
                    <input
                      type="number"
                      min="0"
                      max="99"
                      class="field h-8 px-2 text-xs tabular-nums"
                      value={presetDraft.author_note?.depth ?? 4}
                      oninput={(e) => updateAuthorNote({ depth: Math.max(0, Math.round(Number(e.currentTarget.value) || 0)) })}
                    />
                  </label>
                  <label class="block text-[11px] text-ink-2">
                    <span class="mb-1 block">角色</span>
                    <select
                      class="field h-8 px-2 text-xs"
                      value={presetDraft.author_note?.role ?? 'system'}
                      onchange={(e) => updateAuthorNote({ role: e.currentTarget.value })}
                    >
                      <option value="system">system</option>
                      <option value="user">user</option>
                      <option value="assistant">assistant</option>
                    </select>
                  </label>
                </div>
                <textarea
                  class="field min-h-20 px-2.5 py-2 text-xs"
                  rows="3"
                  value={presetDraft.author_note?.content ?? ''}
                  placeholder="注入在指定深度的补充要求"
                  oninput={(e) => updateAuthorNote({ content: e.currentTarget.value })}
                ></textarea>
              </div>
            </details>

          </section>

          <details class="group rounded-xl border border-line bg-surface" data-testid="preset-permissions-section" open>
            <summary class="flex cursor-pointer list-none items-center gap-2 px-3 py-2.5 text-sm font-semibold text-ink [&::-webkit-details-marker]:hidden">
              <ChevronRight size={14} class="text-ink-3 transition-transform group-open:rotate-90" />
              <span class="mr-auto">预设权限表</span>
              <span class="flex items-center gap-1.5 text-[11px] font-normal text-ink-3">
                {#if globalPermissions?.read_only_lock}
                  <span class="rounded bg-warn-soft px-1.5 py-0.5 text-[10px] font-medium text-warn-text">只读锁定</span>
                {/if}
                <span>{presetPermOverrideCount > 0 ? `已覆盖 ${presetPermOverrideCount} 项` : '跟随全局'}</span>
              </span>
            </summary>
            <div class="border-t border-line px-3 py-2.5">
              {#if globalPermissions}
                <AssistantPermissionsEditor
                  mode="preset"
                  {globalPermissions}
                  value={presetDraft.permissions ?? {}}
                  disabled={assistantRp.busy}
                  onchangePreset={(next) => {
                    if (!presetDraft) return;
                    presetDraft.permissions = next;
                    void savePresetDraft(true);
                  }}
                />
              {:else if data.assistant.error}
                <p class="py-2 text-center text-[11px] text-ink-3">{data.assistant.error}</p>
              {:else}
                <div class="flex items-center justify-center gap-1.5 py-3 text-[11px] text-ink-3">
                  <Loader2 size={12} class="animate-spin" />加载全局权限中…
                </div>
              {/if}
            </div>
          </details>

          <details class="group rounded-xl border border-line bg-surface">
            {@render cardHeading('采样参数与正则净化')}
            <div class="grid grid-cols-2 gap-2 border-t border-line px-3 py-2.5">
              {#each SAMPLER_FIELDS as f (f.key)}
                <label class="block text-[11px] text-ink-2">
                  <span class="mb-1 block">{f.label}</span>
                  <input
                    type="number"
                    step={f.step}
                    class="field h-8 px-2 text-xs tabular-nums"
                    value={presetDraft.sampler?.[f.key] ?? ''}
                    placeholder={f.placeholder}
                    oninput={(e) => updateSampler(f.key, e.currentTarget.value)}
                  />
                </label>
              {/each}
            </div>
            <div class="border-t border-line p-2.5">
              <h4 class="mb-2 text-xs font-medium text-ink">正则净化（{presetCleaners.length}）</h4>
              <RegexCleanerList
                cleaners={presetCleaners}
                busy={assistantRp.busy}
                defaultStage="ai_display"
                presetId={presetDraft.id}
                onSave={savePresetCleaner}
                onDelete={deletePresetCleaner}
              />
            </div>
          </details>

          <div class="flex flex-wrap justify-end gap-1.5">
            {#if assistantRp.presetLocked}
              <button type="button" class="btn min-h-[38px] px-2 text-xs" disabled={assistant.sending || assistantRp.sessionBusy}
                onclick={() => void assistantRp.selectSessionPreset(null)}>跟随角色</button>
            {/if}
            {#if !assistantRp.presetLocked || assistantRp.activePreset?.id !== presetDraft.id}
              <button type="button" class="btn min-h-[38px] px-2 text-xs" disabled={assistant.sending || assistantRp.sessionBusy}
                onclick={() => presetDraft && void assistantRp.selectSessionPreset(presetDraft.id)}>锁定预设</button>
            {/if}
          </div>

          {#if !presetDraft.is_default && !presetDraft.is_builtin && !presetDraft.id.startsWith('builtin-')}
            <div class="flex justify-end">
              <button
                type="button"
                class="btn btn-quiet h-7 gap-1 px-2 text-xs text-danger-text"
                onclick={async () => {
                  if (presetDraft && await assistantRp.deletePreset(presetDraft.id)) {
                    selectedPresetId = null;
                    presetDraft = null;
                  }
                }}
              ><Trash2 size={12} />删除当前预设</button>
            </div>
          {/if}
        {:else}
          <p class="py-8 text-center text-xs text-ink-3">暂无预设</p>
        {/if}
      </div>
    {:else if tab === 'lore'}
      <LorePackBrowser
        packs={assistantRp.lorePacks}
        entries={assistantRp.loreEntries}
        bind:selectedPackId
        mountedPackIds={assistantRp.sessionState.mounted_lore_pack_ids ?? []}
        showMountCheckboxes={true}
        busy={assistantRp.busy || importing || updatingPack}
        onToggleMountPack={(id, mounted) => void toggleMountPack(id, mounted)}
        onCreatePack={async (name) => {
          const created = await assistantRp.createLorePack(name);
          if (created) selectedPackId = created.id;
        }}
        onUpdatePack={handleUpdateLorePack}
        onImportPack={handleImportLorePack}
        onExportPack={handleExportLorePack}
        onDeletePack={async (id) => {
          await assistantRp.deleteLorePack(id);
        }}
        onSaveEntry={(entry) => assistantRp.saveLoreEntry(entry)}
        onDeleteEntry={(id) => assistantRp.deleteLoreEntry(id)}
      />
    {:else}
      <div class="space-y-3">
        <div class="flex items-center gap-1.5">
          <input
            class="field h-8 min-w-0 flex-1 px-2.5 text-xs"
            bind:value={previewDraftText}
            placeholder="可选：输入草稿测试命中世界书"
            onkeydown={(e) => {
              if (e.key === 'Enter') {
                e.preventDefault();
                void assistantRp.fetchPreview(assistant.sessionId, previewDraftText);
              }
            }}
          />
          <button
            type="button"
            class="btn h-8 gap-1 px-2.5 text-xs"
            disabled={assistantRp.previewLoading}
            onclick={() => void assistantRp.fetchPreview(assistant.sessionId, previewDraftText)}
          >
            <RefreshCw size={12} class={assistantRp.previewLoading ? 'animate-spin' : ''} />刷新
          </button>
        </div>

        {#if assistantRp.previewLoading && !assistantRp.preview}
          <div class="flex items-center justify-center gap-2 py-10 text-xs text-ink-3">
            <Loader2 size={14} class="animate-spin" />生成预览中…
          </div>
        {:else if assistantRp.previewError}
          <p class="rounded-xl border border-line bg-sunken/40 p-4 text-center text-xs text-ink-2">
            {assistantRp.previewError}
          </p>
        {:else if assistantRp.preview}
          {const pv = $derived(assistantRp.preview)}
          {const pvRpBuilderOn = $derived(pv.rp_builder_enabled ?? presetRpBuilderEnabled(assistantRp.activePreset))}
          {const pvWebSearchOn = $derived(pv.web_search_enabled ?? presetWebSearchEnabled(assistantRp.activePreset))}
          {const pvShowRpBuilder = $derived(
            pv.rp_builder_enabled === true ||
              Boolean(assistantRp.activePreset?.steps?.some((s) => s && s.marker === 'rpBuilder')),
          )}
          {#if previewBudget && previewBudget.limit > 0}
            <section class="space-y-2 rounded-xl border border-line bg-surface p-3" aria-label="Token 预算">
              <div class="flex items-center justify-between gap-2">
                <h3 class="text-xs font-semibold text-ink">{previewBudget.label}</h3>
                <span class="text-xs text-ink-2 tabular-nums">{previewBudget.total} / {previewBudget.limit} tokens</span>
              </div>
              <div class="h-2 overflow-hidden rounded-full bg-sunken" role="progressbar"
                aria-label={previewBudget.label}
                aria-valuenow={Math.min(previewBudget.total, previewBudget.limit)}
                aria-valuemax={previewBudget.limit}
                aria-valuetext={`${previewBudget.total} / ${previewBudget.limit} tokens`}>
                <div class="h-full rounded-full bg-accent-soft text-accent-text shadow-[inset_0_0_0_1px_currentColor]"
                  style:width={`${Math.min(100, 100 * previewBudget.total / previewBudget.limit)}%`}></div>
              </div>
            </section>
          {/if}
          <div class="flex flex-wrap gap-1.5 text-[11px]">
            <span class="rounded-full px-2 py-0.5 font-medium {pv.tieba_tools_enabled ? 'bg-ok-soft text-ok-text' : 'bg-sunken text-ink-3'}">
              贴吧工具：{pv.tieba_tools_enabled ? '开' : '关'}
            </span>
            <span class="rounded-full px-2 py-0.5 font-medium {pv.tieba_context_enabled ? 'bg-accent-soft text-accent-text' : 'bg-sunken text-ink-3'}">
              页面上下文：{pv.tieba_context_enabled ? '开' : '关'}
            </span>
            <span class="rounded-full px-2 py-0.5 font-medium {pvWebSearchOn ? 'bg-ok-soft text-ok-text' : 'bg-sunken text-ink-3'}">
              联网搜索：{pvWebSearchOn ? '开' : '关'}
            </span>
            {#if pvShowRpBuilder}
              <span class="rounded-full px-2 py-0.5 font-medium {pvRpBuilderOn ? 'bg-accent-soft text-accent-text' : 'bg-sunken text-ink-3'}">
                角色工坊：{pvRpBuilderOn ? '开' : '关'}
              </span>
            {/if}
            <span class="rounded-full bg-sunken px-2 py-0.5 text-ink-2 tabular-nums">
              命中世界书 {pv.triggered_lore.length} 条
            </span>
            <span class="rounded-full bg-sunken px-2 py-0.5 text-ink-2 tabular-nums">
              约 {pv.total_estimated_tokens} tokens
            </span>
          </div>

          {#if pv.triggered_lore.length > 0}
            <div class="flex flex-wrap gap-1">
              {#each pv.triggered_lore as item, li (uniqueKey(item.entry_id ?? item.id ?? item.title, li))}
                {const badge = $derived(triggeredLoreBadge(item))}
                <span
                  class="inline-flex max-w-full items-center gap-1 rounded-full border border-line bg-surface px-2 py-1 text-[11px] text-ink-2"
                  title={badge.detail ? `${badge.label} · ${badge.detail}` : badge.label}
                >
                  <span>{badge.dot}</span>
                  <span class="min-w-0 truncate font-medium">{item.title}</span>
                  {#if badge.dot === '🟣' || badge.dot === '📌' || badge.detail}
                    <span class="max-w-40 shrink-0 truncate rounded px-1 text-[10px] tabular-nums {badge.dot === '🟣' ? 'bg-accent-soft text-accent-text' : 'bg-sunken text-ink-3'}">
                      {badge.label}{badge.detail ? ` ${badge.detail}` : ''}
                    </span>
                  {/if}
                </span>
              {/each}
            </div>
          {/if}

          <div class="space-y-1.5">
            {#each pv.messages as msg, mi (mi)}
              <details class="rounded-xl border border-line bg-surface" open={mi < 2}>
                <summary class="flex cursor-pointer items-center gap-2 px-3 py-2 text-xs">
                  <span class="shrink-0 rounded-full px-2 py-0.5 font-mono text-[10px] {msg.role === 'assistant' ? 'bg-ok-soft text-ok-text' : msg.role === 'user' ? 'bg-accent-soft text-accent-text' : 'bg-sunken text-ink-2'}">{msg.role.toUpperCase()}</span>
                  <span class="min-w-0 flex-1 truncate font-medium text-ink">{msg.name || msg.source || `消息 #${mi + 1}`}</span>
                  {#if typeof msg.estimated_tokens === 'number'}
                    <span class="shrink-0 text-[10px] text-ink-3 tabular-nums">~{msg.estimated_tokens} tok</span>
                  {/if}
                </summary>
                <pre class="max-h-60 overflow-auto border-t border-line bg-sunken/35 px-3 py-2 font-sans text-[11px] leading-relaxed whitespace-pre-wrap wrap-break-word text-ink-2">{msg.content}</pre>
              </details>
            {/each}
          </div>
        {:else}
          <p class="py-8 text-center text-xs text-ink-3">点击刷新查看发送给模型的完整提示词</p>
        {/if}
      </div>
    {/if}
  </div>
</div>

{#snippet cardHeading(title: string)}
  <summary class="flex min-h-[38px] cursor-pointer list-none items-center gap-2 px-3 py-2.5 text-sm font-semibold text-ink [&::-webkit-details-marker]:hidden">
    <ChevronRight size={14} class="text-ink-3 transition-transform group-open:rotate-90" />
    {title}
  </summary>
{/snippet}
