<script lang="ts">
  import Select from '$lib/components/ui/Select.svelte';
  import { untrack } from 'svelte';
  import { slide } from 'svelte/transition';
  import { api, errorText } from '$lib/api';
  import { assistant } from '$lib/stores/assistant.svelte';
  import { assistantRp } from '$lib/stores/assistant-rp.svelte';
  import { data } from '$lib/stores/data.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import { uniqueKey } from '$lib/utils/dedupe';
  import type { AssistantPermissionDomain, AssistantReplyLength, PermissionPolicy } from '$lib/types';

  const REPLY_LENGTH_OPTIONS: Array<{ value: AssistantReplyLength; label: string; desc: string }> = [
    { value: 'short', label: '短聊（默认）', desc: '1–3 句口语接茬，看帖抓重点，告别汇报长文' },
    { value: 'balanced', label: '适中', desc: '1–2 段自然展开，适合正常讨论' },
    { value: 'detailed', label: '详聊', desc: '不限制篇幅，适合长文分析或深度推演' },
  ];
  import { permissionDomain, protocol as protocolLabel } from '$lib/utils/labels';
  import type { AssistantConfigWithVoice, VoiceInputMode } from '$lib/utils/voice-input';

  const VOICE_MODE_OPTIONS: Array<{ value: VoiceInputMode; label: string; desc: string }> = [
    { value: 'auto', label: '自动选择（默认）', desc: '有 Gemini / OpenAI 兼容接口时优先走云端，否则回退系统语音' },
    { value: 'cloud', label: '云端转写 API', desc: '录音后调用转写接口，识别更准且标点自然' },
    { value: 'native', label: '系统原生语音', desc: '调用设备自带语音识别，不消耗模型额度' },
  ];
  const VOICE_SEND_OPTIONS: Array<{ value: boolean; label: string; desc: string }> = [
    { value: false, label: '填入输入框（可先编辑）', desc: '转写完成后放入草稿，方便修改错别字再发送' },
    { value: true, label: '自动发送', desc: '转写完成后直接发送，适合连续口语交流' },
  ];
  import SearchableSelect from '../ai/SearchableSelect.svelte';
  import { characterAvatarUrl, characterOption, type SearchableOption } from '../ai/rp-display';
  import AssistantPermissionsEditor from '../ai/AssistantPermissionsEditor.svelte';
  import Field from '../ui/Field.svelte';
  import State from '../ui/State.svelte';
  import KnowledgeSyncBar from '../knowledge/KnowledgeSyncBar.svelte';
  import { saveAssistant } from './save';
  import Section from './Section.svelte';

  $effect(() => {
    data.assistant.ensure();
    data.lore.ensure();
    data.providers.ensure();
  });
  const config = $derived(data.assistant.value);
  const voiceConfig = $derived(config as AssistantConfigWithVoice | null);
  const voiceMode = $derived<VoiceInputMode>(voiceConfig?.voice_input_mode ?? 'auto');
  const voiceAutoSend = $derived(Boolean(voiceConfig?.voice_auto_send));
  const sttProviderId = $derived(voiceConfig?.stt_provider_id ?? '');
  const savedSttModel = $derived(voiceConfig?.stt_model ?? '');
  const sttProviderOptions = $derived.by(() => {
    const enabled = data.providers.value.filter((p) => p.enabled);
    const list = [
      {
        value: '',
        label: '自动跟随（推荐）',
        description: '优先使用助手主模型或任意支持转写的已启用供应商',
      },
      ...enabled.map((p) => ({
        value: p.id,
        label: p.name,
        description: `${protocolLabel[p.protocol]?.label ?? p.protocol}${p.model_name ? ` · ${p.model_name}` : ''}`,
      })),
    ];
    if (sttProviderId && !enabled.some((p) => p.id === sttProviderId)) {
      const saved = data.providers.value.find((p) => p.id === sttProviderId);
      list.push({
        value: sttProviderId,
        label: saved ? `${saved.name}（已停用）` : '已保存供应商（不可用）',
        description: '建议重新选择或切回自动跟随',
      });
    }
    return list;
  });
  const defaultCharacterId = $derived(assistantRp.globalCharacterId);
  const selectedCharacter = $derived(assistantRp.characters.find((card) => card.id === defaultCharacterId));
  const selectedAvatar = $derived(selectedCharacter && characterAvatarUrl(selectedCharacter));
  const BUILTIN_OPTIONS: SearchableOption[] = [
    { value: 'builtin-assistant', label: '贴吧助手', badge: '默认' },
    { value: 'builtin-kurisu', label: '牧濑红莉栖 (Amadeus)', badge: '内置' },
  ];
  const characterOptions = $derived.by(() => {
    const cards = assistantRp.characters.map((card) =>
      characterOption(card, card.id === defaultCharacterId ? '默认' : undefined),
    );
    return BUILTIN_OPTIONS.map((fallback) => cards.find((card) => card.value === fallback.value) ?? fallback)
      .concat(cards.filter((card) => !BUILTIN_OPTIONS.some((builtin) => builtin.value === card.value)));
  });
  const selectedRoleName = $derived(characterOptions.find((option) => option.value === defaultCharacterId)?.label ?? '角色卡');
  const boundPreset = $derived(assistantRp.presets.find((preset) => preset.id === assistantRp.linkedPresetId(selectedCharacter ?? null)));
  const boundPack = $derived(assistantRp.lorePacks.find((pack) =>
    selectedCharacter?.bound_lore_pack_ids?.includes(pack.id) || pack.character_id === defaultCharacterId,
  ));
  const carryRules = $derived.by(() => {
    const privatePacks = new Set(assistantRp.lorePacks.filter((pack) => pack.shared_with_analysis === false).map((pack) => pack.id));
    return data.lore.value.filter((entry) => entry.shared_with_analysis !== false &&
      (!entry.pack_id || (!entry.pack_id.startsWith('builtin-kurisu') && !entry.pack_id.startsWith('rpx-') && !privatePacks.has(entry.pack_id))));
  });

  $effect(() => {
    if (config) untrack(() => void assistantRp.ensureOverview().catch(() => undefined));
  });
  const DOMAINS = Object.entries(permissionDomain) as Array<[AssistantPermissionDomain, (typeof permissionDomain)[AssistantPermissionDomain]]>;
  const DEFAULTS: Record<AssistantPermissionDomain, PermissionPolicy> = {
    browse_read: 'direct', local_annotation: 'confirm', moderation_write: 'confirm', loop_ban_write: 'confirm',
    rule_management: 'confirm', notification_config: 'confirm', embedded_browser: 'direct',
  };
  const STYLES = [
    { label: '干练', text: '你是贴吧 Prime 的随身助手。回答直接干练、有理有据，帮助用户高效逛贴、管理贴吧与编排巡检规则。' },
    { label: '亲切', text: '你是贴吧 Prime 的随身助手。语气亲切自然，像一位熟悉贴吧的老朋友，先说结论，再耐心解释原因。' },
    { label: '严谨', text: '你是贴吧 Prime 的随身助手。逐条列出依据和不确定之处，涉及处置时先说明影响范围，再给出建议。' },
  ];
  let persona = $state<string | null>(null);
  let sttModelDraft = $state<string | null>(null);
  let saving = $state(false);
  let importingCharacter = $state(false);
  let charImportEl = $state<HTMLInputElement>();

  async function saveVoice(mutate: (config: AssistantConfigWithVoice) => void) {
    await saveLocked((c) => mutate(c as AssistantConfigWithVoice));
    if (assistant.assistantConfig && data.assistant.value) {
      assistant.assistantConfig = data.assistant.value;
    }
  }

  async function saveSttModel() {
    const trimmed = sttModelValue.trim();
    const nextModel = trimmed || null;
    await saveVoice((c) => {
      c.stt_model = nextModel;
    });
    const persisted = (data.assistant.value as AssistantConfigWithVoice | null)?.stt_model ?? null;
    if (persisted === nextModel) {
      sttModelDraft = null;
      ui.toast('已保存转写模型设置', 'success');
    }
  }

  async function handleImportCharacter(e: Event) {
    const el = e.currentTarget as HTMLInputElement;
    const file = el.files?.[0];
    el.value = '';
    if (!file || importingCharacter) return;
    importingCharacter = true;
    try {
      const res = await api.rp.importCharacterCard(file);
      await assistantRp.ensure(true);
      await saveLocked((current) => {
        current.default_character_id = res.card.id;
      });
      const extras: string[] = [];
      if (res.imported_lore_count > 0) extras.push(`世界书 ${res.imported_lore_count} 条`);
      if (res.imported_cleaner_count > 0) extras.push(`正则 ${res.imported_cleaner_count} 条`);
      ui.toast(
        extras.length
          ? `已导入「${res.card.name}」（含${extras.join('、')}）并设为默认角色`
          : `已导入「${res.card.name}」并设为默认角色`,
        'success',
      );
    } catch (err) {
      ui.toast(errorText(err), 'danger');
    } finally {
      importingCharacter = false;
    }
  }
  async function saveLocked(mutate: (config: import('$lib/types').AssistantConfig) => void) {
    if (saving) return;
    saving = true;
    try {
      await saveAssistant(mutate);
    } finally {
      saving = false;
    }
  }
  const personaText = $derived(persona ?? config?.persona_instruction ?? '');
  const sttModelValue = $derived(sttModelDraft ?? savedSttModel);
  const sttModelDirty = $derived(sttModelDraft !== null && sttModelDraft.trim() !== savedSttModel);
  const isDefault = $derived(!!config && !config.permissions.read_only_lock && DOMAINS.every(([d]) => config.permissions[d] === DEFAULTS[d]));
</script>

{#if !config}
  {#if data.assistant.error}<State text={data.assistant.error} retry={() => data.assistant.load()} />{:else}<State loading />{/if}
{:else}
  {const permissions = $derived(config.permissions)}
  <Section title="助手权限" tip="选「需确认」时，助手会先弹出操作确认卡，确认后才执行">
    {#snippet action()}
      {#if !isDefault}<button class="btn btn-quiet" disabled={saving} onclick={() => void saveLocked((c) => Object.assign(c.permissions, DEFAULTS, { read_only_lock: false }))}>恢复默认</button>{/if}
    {/snippet}
    <AssistantPermissionsEditor
      mode="global"
      {permissions}
      disabled={saving}
      onToggleReadOnly={(on) => void saveLocked((c) => (c.permissions.read_only_lock = on))}
      onChangePolicy={(domain, policy) => void saveLocked((c) => (c.permissions[domain] = policy))}
    />
  </Section>

  <Section title="聊天显示">
    <Field label="思考过程（CoT）">
      <Select
        class="w-full px-2.5 py-2 text-sm sm:max-w-xs"
        title="思考过程（CoT）显示"
        value={config.thinking_display_policy ?? 'follow_preset'}
        options={[
          { value: 'follow_preset', label: '跟随预设（推荐）' },
          { value: 'always_hide', label: '始终隐藏' },
          { value: 'always_collapse', label: '始终折叠' },
        ]}
        disabled={saving}
        onchange={(v) => {
          const policy = String(v);
          void saveLocked((c) => (c.thinking_display_policy = policy));
        }}
      />
    </Field>
  </Section>

  <Section title="词库与指南在线更新">
    <KnowledgeSyncBar onSynced={() => void data.lore.load()} />
  </Section>

  <Section title="默认角色">
    <div class="space-y-3 rounded-xl border border-line bg-surface p-3.5">
      <div class="flex items-center gap-2">
        <div class="min-w-0 flex-1">
          <SearchableSelect
            options={characterOptions}
            value={defaultCharacterId}
            placeholder="默认角色"
            searchPlaceholder="搜索角色…"
            disabled={saving}
            onchange={(id) => void saveLocked((current) => { current.default_character_id = id; })}
          />
        </div>
        <input
          bind:this={charImportEl}
          type="file"
          accept="*/*"
          class="sr-only"
          onchange={handleImportCharacter}
        />
        <button
          type="button"
          class="btn btn-primary min-h-[38px] shrink-0"
          disabled={importingCharacter || saving}
          onclick={() => charImportEl?.click()}
        >
          {importingCharacter ? '导入中…' : '导入角色卡'}
        </button>
        <button type="button" class="btn min-h-[38px] shrink-0" onclick={() => ui.openAssistantRp({ tab: 'characters', characterId: defaultCharacterId })}>管理角色卡</button>
      </div>

      {#if defaultCharacterId === 'builtin-assistant'}
        <div class="space-y-2 border-t border-line pt-3" transition:slide={{ duration: 150 }}>
          <div class="flex flex-wrap gap-1.5">
            {#each STYLES as style (style.label)}
              <button type="button" class="chip" aria-pressed={personaText === style.text} onclick={() => (persona = style.text)}>{style.label}</button>
            {/each}
          </div>
          <textarea class="field field-sizing-content min-h-24" rows="4" value={personaText} oninput={(e) => (persona = e.currentTarget.value)} aria-label="人设与回复风格"></textarea>
          {#if persona !== null && persona !== config.persona_instruction}
            <div class="flex justify-end gap-2">
              <button type="button" class="btn" onclick={() => (persona = null)}>还原</button>
              <button type="button" class="btn btn-primary" disabled={saving} onclick={async () => {
                const text = personaText;
                await saveLocked((c) => (c.persona_instruction = text));
                if (data.assistant.value?.persona_instruction === text) persona = null;
              }}>{saving ? '保存中…' : '保存风格'}</button>
            </div>
          {/if}
        </div>
      {:else}
        <article class="grid grid-cols-[auto_minmax(0,1fr)] items-start gap-x-3 gap-y-2.5 rounded-xl border border-line bg-raised/70 p-3.5 sm:grid-cols-[auto_minmax(0,1fr)_auto]">
          {#if selectedAvatar}
            <img src={selectedAvatar} alt="" class="h-20 w-14 rounded-lg border border-line object-cover" />
          {:else}
            <span class="grid h-20 w-14 place-items-center rounded-lg border border-line bg-sunken text-xl font-semibold text-ink-2" aria-hidden="true">{Array.from(selectedRoleName)[0]}</span>
          {/if}
          <div class="min-w-0 space-y-1.5">
            <div class="flex flex-wrap items-center gap-x-2 gap-y-1">
              <h3 class="font-semibold text-ink">{selectedRoleName}</h3>
              {#each (defaultCharacterId.startsWith('builtin-') ? ['内置'] : selectedCharacter?.tags?.slice(0, 3) ?? []) as tag, i (uniqueKey(tag, i))}
                <span class="rounded-full bg-accent-soft px-1.5 py-0.5 text-[10px] text-accent-text">{tag}</span>
              {/each}
            </div>
            {#if selectedCharacter?.description}
              <p class="line-clamp-2 text-xs text-ink-2">{selectedCharacter.description}</p>
            {/if}
            <div class="flex flex-wrap gap-1 text-[11px] text-ink-2">
              <span class="max-w-full truncate rounded-full bg-sunken px-2 py-0.5">预设：{boundPreset?.name ?? '默认'}</span>
              <span class="max-w-full truncate rounded-full bg-sunken px-2 py-0.5">世界书：{boundPack ? `${boundPack.name} · ${boundPack.entry_count} 条` : '未关联'}</span>
            </div>
          </div>
          <div class="col-span-2 flex flex-wrap gap-1.5 sm:col-span-1 sm:flex-col">
            <button type="button" class="btn min-h-[38px] px-2 text-xs" onclick={() => ui.openAssistantRp({ tab: 'characters', characterId: defaultCharacterId })}>编辑角色卡</button>
            <button type="button" class="btn min-h-[38px] px-2 text-xs" disabled={!boundPack} onclick={() => ui.openAssistantRp({ tab: 'lore', packId: boundPack?.id })}>查看世界书</button>
          </div>
        </article>
      {/if}
    </div>
  </Section>

  <Section title="回复篇幅">
    <p class="mb-2.5 text-xs text-ink-3">控制 AI 助手与角色卡的默认说话节奏；可在助手的「预设」中按预设单独覆盖。</p>
    <div class="grid gap-2 sm:grid-cols-3" data-testid="settings-reply-length">
      {#each REPLY_LENGTH_OPTIONS as opt (opt.value)}
        <button
          type="button"
          class="flex flex-col items-start rounded-xl border px-3 py-2.5 text-left transition-colors {(config.reply_length ?? 'short') === opt.value
            ? 'border-accent bg-accent-soft/60 text-ink'
            : 'border-line bg-raised/50 text-ink-2 hover:border-line-strong hover:text-ink'}"
          disabled={saving}
          aria-pressed={(config.reply_length ?? 'short') === opt.value}
          onclick={async () => {
            await saveLocked((c) => {
              c.reply_length = opt.value;
            });
            if (assistant.assistantConfig && data.assistant.value) {
              assistant.assistantConfig = data.assistant.value;
            }
          }}
        >
          <span class="text-sm font-medium {(config.reply_length ?? 'short') === opt.value ? 'text-accent-text' : 'text-ink'}">{opt.label}</span>
          <span class="mt-0.5 text-[11px] leading-snug text-ink-3">{opt.desc}</span>
        </button>
      {/each}
    </div>
  </Section>

  <Section title="语音输入">
    <div class="space-y-4" data-testid="settings-voice-input">
      <div class="grid gap-2 sm:grid-cols-3" role="group" aria-label="识别模式">
        {#each VOICE_MODE_OPTIONS as opt (opt.value)}
          <button
            type="button"
            class="flex flex-col items-start rounded-xl border px-3 py-2.5 text-left transition-colors {voiceMode === opt.value
              ? 'border-accent bg-accent-soft/60 text-ink'
              : 'border-line bg-raised/50 text-ink-2 hover:border-line-strong hover:text-ink'}"
            disabled={saving}
            aria-pressed={voiceMode === opt.value}
            onclick={() => void saveVoice((c) => { c.voice_input_mode = opt.value; })}
          >
            <span class="text-sm font-medium {voiceMode === opt.value ? 'text-accent-text' : 'text-ink'}">{opt.label}</span>
            <span class="mt-0.5 text-[11px] leading-snug text-ink-3">{opt.desc}</span>
          </button>
        {/each}
      </div>

      {#if voiceMode !== 'native'}
        <div class="grid gap-3 sm:grid-cols-2">
          <Field label="云端转写供应商">
            <Select
              class="w-full px-2.5 py-2 text-sm"
              title="云端转写供应商"
              value={sttProviderId}
              options={sttProviderOptions}
              disabled={saving}
              onchange={(v) => {
                const next = String(v || '').trim() || null;
                void saveVoice((c) => { c.stt_provider_id = next; });
              }}
            />
          </Field>

          <Field label="转写模型名">
            <input
              type="text"
              class="field"
              value={sttModelValue}
              disabled={saving}
              placeholder="留空自动（Gemini 用当前模型，OpenAI 兼容默认 whisper-1 / SenseVoiceSmall）"
              oninput={(e) => (sttModelDraft = e.currentTarget.value)}
              onkeydown={(e) => {
                if (e.key === 'Enter' && sttModelDirty && !saving) {
                  e.preventDefault();
                  void saveSttModel();
                }
              }}
            />
            {#if sttModelDirty}
              <div class="mt-2 flex justify-end gap-2">
                <button type="button" class="btn" onclick={() => (sttModelDraft = null)}>还原</button>
                <button type="button" class="btn btn-primary" disabled={saving} onclick={() => void saveSttModel()}>
                  {saving ? '保存中…' : '保存'}
                </button>
              </div>
            {/if}
          </Field>
        </div>
      {/if}

      <Field label="转写完成后行为" group>
        <div class="grid gap-2 sm:grid-cols-2">
          {#each VOICE_SEND_OPTIONS as opt (String(opt.value))}
            <button
              type="button"
              class="flex flex-col items-start rounded-xl border px-3 py-2.5 text-left transition-colors {voiceAutoSend === opt.value
                ? 'border-accent bg-accent-soft/60 text-ink'
                : 'border-line bg-raised/50 text-ink-2 hover:border-line-strong hover:text-ink'}"
              disabled={saving}
              aria-pressed={voiceAutoSend === opt.value}
              onclick={() => void saveVoice((c) => { c.voice_auto_send = opt.value; })}
            >
              <span class="text-sm font-medium {voiceAutoSend === opt.value ? 'text-accent-text' : 'text-ink'}">{opt.label}</span>
              <span class="mt-0.5 text-[11px] leading-snug text-ink-3">{opt.desc}</span>
            </button>
          {/each}
        </div>
      </Field>
    </div>
  </Section>

  <Section title="随身吧规">
    {#if carryRules.length}
      <div class="flex flex-wrap gap-1.5">
        {#each carryRules as entry, i (uniqueKey(entry.id, i))}
          <button
            class="chip"
            disabled={saving}
            aria-pressed={config.mounted_lore_ids.includes(entry.id)}
            onclick={() => void saveLocked((c) => (c.mounted_lore_ids = c.mounted_lore_ids.includes(entry.id) ? c.mounted_lore_ids.filter((id) => id !== entry.id) : [...c.mounted_lore_ids, entry.id]))}>{entry.title}</button
          >
        {/each}
      </div>
    {:else}<p class="text-sm text-ink-3">暂无吧规</p>{/if}
  </Section>
{/if}
