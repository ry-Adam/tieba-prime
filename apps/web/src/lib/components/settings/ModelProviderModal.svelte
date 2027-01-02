<script lang="ts">
  import Select from '$lib/components/ui/Select.svelte';
  import { untrack } from 'svelte';
  import { uniqueKey } from '$lib/utils/dedupe';
  import Check from 'lucide-svelte/icons/check';
  import CheckCircle2 from 'lucide-svelte/icons/check-circle-2';
  import ChevronDown from 'lucide-svelte/icons/chevron-down';
  import RefreshCw from 'lucide-svelte/icons/refresh-cw';
  import Search from 'lucide-svelte/icons/search';
  import X from 'lucide-svelte/icons/x';
  import { api, errorText } from '$lib/api';
  import { formatActionError } from '$lib/utils/error';
  import { ui } from '$lib/stores/ui.svelte';
  import type {
    CreateModelProviderRequest,
    DiscoveredModel,
    ModelProtocol,
    ModelProvider,
    ThinkingEffort,
    VendorPreset,
  } from '$lib/types';
  import { newId } from '$lib/utils/format';
  import { protocol, thinkingEffort as thinkingLabels } from '$lib/utils/labels';
  import { isSecretName } from '$lib/utils/redact';
  import Badge from '../ui/Badge.svelte';
  import Field from '../ui/Field.svelte';
  import Modal from '../ui/Modal.svelte';
  import Segmented from '../ui/Segmented.svelte';

  interface Props {
    mode: 'create' | 'edit' | 'clone';
    source?: ModelProvider | null;
    vendors: VendorPreset[];
    onsaved: (provider: ModelProvider) => void;
    ondeleted?: (id: string) => void;
    onclose: () => void;
  }

  let { mode, source = null, vendors, onsaved, ondeleted, onclose }: Props = $props();

  const MASK = '••••••';
  const CUSTOM_VENDOR = '__custom__';
  const PROTOCOLS = Object.entries(protocol) as Array<[ModelProtocol, (typeof protocol)[ModelProtocol]]>;
  const THINKING_OPTIONS: Array<{ value: ThinkingEffort; label: string }> = [
    { value: 'auto', label: thinkingLabels.auto },
    { value: 'off', label: thinkingLabels.off },
    { value: 'low', label: thinkingLabels.low },
    { value: 'medium', label: thinkingLabels.medium },
    { value: 'high', label: thinkingLabels.high },
  ];

  const REGION_ORDER: Record<string, number> = { cn: 0, global: 1, local: 2 };
  const REGION_TABS: Array<{ value: string; label: string }> = [
    { value: 'all', label: '全部' },
    { value: 'cn', label: '国内' },
    { value: 'global', label: '国际' },
    { value: 'local', label: '本地' },
  ];

  const isEdit = $derived(mode === 'edit' && !!source);
  const isClone = $derived(mode === 'clone' && !!source);
  const title = $derived(isEdit ? '编辑模型' : isClone ? '克隆模型' : '添加模型');

  // 初始草稿仅按挂载快照建立一次，后续均由表单自身状态维护
  const initHeaders = (p: ModelProvider, cloneMode: boolean) =>
    p.extra_headers
      .map(([k, v]) => `${k}: ${isSecretName(k) ? (cloneMode ? '' : MASK) : v}`)
      .join('\n');

  const initial = untrack(() => ({
    name: source ? (mode === 'clone' ? `${source.name} 副本` : source.name) : '',
    protocol: (source?.protocol ?? 'open_ai_compat') as ModelProtocol,
    base: source?.base_url ?? '',
    model: source?.model_name ?? '',
    hasKey: mode === 'edit' && !!source?.has_api_key,
    headers: source ? initHeaders(source, mode === 'clone') : '',
    savedHeaders:
      mode === 'edit' && source ? ($state.snapshot(source.extra_headers) as Array<[string, string]>) : [],
    vision: source?.supports_vision ?? false,
    tools: source?.supports_tools ?? true,
    thinking: (source?.thinking_effort ?? 'auto') as ThinkingEffort,
    maxTokens: source?.max_tokens ?? 4096,
    temperature: source ? Number(source.temperature.toFixed(2)) : 0.3,
    timeout: source?.timeout_secs ?? 60,
    enabled: source?.enabled ?? true,
    selectedVendorId: source ? CUSTOM_VENDOR : '',
  }));

  let name = $state(initial.name);
  let selectedProtocol = $state<ModelProtocol>(initial.protocol);
  let base = $state(initial.base);
  let model = $state(initial.model);
  let modelPlaceholder = $state('手动填写或先拉取模型');
  let key = $state('');
  let hasKey = $state(initial.hasKey);
  let headers = $state(initial.headers);
  let savedHeaders = $state<Array<[string, string]>>(initial.savedHeaders);
  let vision = $state(initial.vision);
  let tools = $state(initial.tools);
  let thinking = $state<ThinkingEffort>(initial.thinking);
  let maxTokens = $state(initial.maxTokens);
  let temperature = $state(initial.temperature);
  let timeout = $state(initial.timeout);
  let enabled = $state(initial.enabled);

  let selectedVendorId = $state<string>(initial.selectedVendorId);
  let regionFilter = $state<string>('all');
  let lastPresetName = $state('');
  let lastPresetModel = $state('');

  let discovered = $state<DiscoveredModel[]>([]);
  let discovering = $state(false);
  let probeStatus = $state<{ tone: 'ok' | 'info' | 'error'; text: string } | null>(null);
  let pickerOpen = $state(false);
  let modelSearch = $state('');
  let saving = $state(false);

  let keyInput = $state<HTMLInputElement>();
  let modelInput = $state<HTMLInputElement>();
  let searchInput = $state<HTMLInputElement>();
  let cloneFocused = false;

  // 按已保存地址回显命中的厂商芯片
  const matchedVendorId = $derived.by(() => {
    if (selectedVendorId && selectedVendorId !== CUSTOM_VENDOR) return selectedVendorId;
    const norm = base.trim().replace(/\/+$/, '').toLowerCase();
    if (!norm) return selectedVendorId;
    return vendors.find((v) => v.base_url.trim().replace(/\/+$/, '').toLowerCase() === norm)?.id ?? CUSTOM_VENDOR;
  });

  const requiresKey = $derived.by(() => {
    if (matchedVendorId && matchedVendorId !== CUSTOM_VENDOR) {
      const matched = vendors.find((v) => v.id === matchedVendorId);
      if (matched) return matched.requires_key;
    }
    return selectedProtocol !== 'ollama';
  });

  $effect(() => {
    if (cloneFocused || mode !== 'clone' || !source) return;
    cloneFocused = true;
    if (requiresKey && source.has_api_key) {
      keyInput?.focus();
    } else {
      modelInput?.focus();
    }
  });

  const sortedVendors = $derived(
    [...vendors].sort(
      (a, b) => (REGION_ORDER[a.region] ?? 9) - (REGION_ORDER[b.region] ?? 9),
    ),
  );

  const visibleVendors = $derived(
    regionFilter === 'all'
      ? sortedVendors
      : sortedVendors.filter((v) => v.region === regionFilter),
  );

  const hasMultipleRegions = $derived(new Set(vendors.map((v) => v.region)).size > 1);

  // 搜索与分组（300+ 模型秒级过滤）
  const groupedModels = $derived.by(() => {
    const q = modelSearch.trim().toLowerCase();
    const list = q
      ? discovered.filter(
          (m) =>
            m.id.toLowerCase().includes(q) ||
            m.label.toLowerCase().includes(q) ||
            (m.display_name ?? '').toLowerCase().includes(q) ||
            (m.group ?? '').toLowerCase().includes(q),
        )
      : discovered;

    // eslint-disable-next-line svelte/prefer-svelte-reactivity -- local grouping Map inside $derived.by
    const map = new Map<string, DiscoveredModel[]>();
    for (const item of list) {
      const groupName = item.group?.trim() || '其他';
      let bucket = map.get(groupName);
      if (!bucket) {
        bucket = [];
        map.set(groupName, bucket);
      }
      bucket.push(item);
    }
    return {
      total: list.length,
      groups: Array.from(map.entries()).map(([group, items]) => ({ group, items })),
    };
  });

  function clearProbe() {
    discovered = [];
    pickerOpen = false;
    modelSearch = '';
    probeStatus = null;
  }

  function applyVendor(v: VendorPreset) {
    selectedVendorId = v.id;
    selectedProtocol = v.protocol;
    base = v.base_url;
    modelPlaceholder = v.default_model || '手动填写或先拉取模型';
    if (!name.trim() || name === lastPresetName) {
      name = v.name;
    }
    if (!isEdit && (!model.trim() || model === lastPresetModel)) {
      model = v.default_model;
    }
    lastPresetName = v.name;
    lastPresetModel = v.default_model;
    clearProbe();
  }

  function selectCustom() {
    selectedVendorId = CUSTOM_VENDOR;
    modelPlaceholder = '手动填写或先拉取模型';
    clearProbe();
  }

  async function discover() {
    if (!base.trim()) return;
    discovering = true;
    probeStatus = null;
    try {
      const res = await api.discoverModels({
        id: isEdit && source ? source.id : null,
        protocol: selectedProtocol,
        base_url: base.trim().replace(/\/+$/, ''),
        api_key: key.trim() || null,
      });
      discovered = res.models;
      if (res.url_corrected && res.resolved_base_url) {
        base = res.resolved_base_url;
        probeStatus = {
          tone: 'ok',
          text: `已自动匹配有效地址 · ${res.latency_ms}ms`,
        };
      } else if (res.hint) {
        probeStatus = { tone: 'info', text: res.hint };
      }

      if (!res.models.length) {
        pickerOpen = false;
        ui.toast('未拉取到可用模型，可直接填写模型名');
      } else {
        pickerOpen = true;
        modelSearch = '';
        ui.toast(
          res.url_corrected
            ? `已拉取 ${res.models.length} 个模型 · 已自动校正地址`
            : `已拉取 ${res.models.length} 个模型 · ${res.latency_ms}ms`,
          'success',
        );
        queueMicrotask(() => searchInput?.focus());
      }
    } catch (e) {
      probeStatus = { tone: 'error', text: formatActionError('拉取模型失败', e) };
    } finally {
      discovering = false;
    }
  }

  function pickModel(m: DiscoveredModel) {
    model = m.id;
    vision = m.supports_vision;
    tools = m.supports_tools;
    pickerOpen = false;
  }

  async function save() {
    if (!model.trim() || !base.trim()) return;
    const parsedHeaders = headers.split('\n').flatMap((line): Array<[string, string]> => {
      const at = line.indexOf(':');
      if (at <= 0) return [];
      const [hName, hVal] = [line.slice(0, at).trim(), line.slice(at + 1).trim()];
      if (!hName) return [];
      const kept = savedHeaders.find(([k]) => k.toLowerCase() === hName.toLowerCase())?.[1];
      const finalVal = hVal === MASK ? (kept ?? '') : hVal;
      return finalVal ? [[hName, finalVal]] : [];
    });

    const targetId = isEdit && source ? source.id : newId();
    const body: CreateModelProviderRequest = {
      id: targetId,
      name: name.trim() || model.trim(),
      protocol: selectedProtocol,
      base_url: base.trim().replace(/\/+$/, ''),
      model_name: model.trim(),
      api_key: key.trim() || null,
      extra_headers: parsedHeaders,
      supports_vision: vision,
      supports_tools: tools,
      thinking_effort: thinking,
      max_tokens: maxTokens ?? 4096,
      temperature: Number.isFinite(temperature) ? temperature : 0.3,
      timeout_secs: timeout ?? 60,
      enabled,
    };

    saving = true;
    try {
      const saved =
        isEdit && source
          ? await api.updateModelProvider(source.id, body)
          : await api.createModelProvider(body);
      onsaved(saved);
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      saving = false;
    }
  }

  async function handleDelete() {
    if (!isEdit || !source || !ondeleted) return;
    const { ok } = await ui.ask({
      title: `删除模型「${source.name}」？`,
      body: '已分配给它的场景将改用备用模型。',
      okLabel: '删除',
      danger: true,
    });
    if (!ok) return;
    saving = true;
    try {
      await api.deleteProvider(source.id);
      ondeleted(source.id);
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      saving = false;
    }
  }
</script>

<Modal {title} width={580} locked={saving} {onclose}>
  <div class="flex flex-col gap-4">
    <!-- 厂商快捷选择（全部来自后端目录） -->
    {#if vendors.length}
      <div class="flex flex-col gap-2">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <span class="text-sm text-ink-2">厂商</span>
          {#if hasMultipleRegions && vendors.length > 8}
            <div class="flex items-center gap-1">
              {#each REGION_TABS as tab (tab.value)}
                <button
                  type="button"
                  aria-pressed={regionFilter === tab.value}
                  class="rounded-md px-2 py-0.5 text-xs transition-colors max-md:min-h-9 pointer-coarse:min-h-9 {regionFilter === tab.value
                    ? 'bg-accent-soft font-medium text-accent-text'
                    : 'text-ink-3 hover:bg-hover hover:text-ink'}"
                  onclick={() => (regionFilter = tab.value)}
                >
                  {tab.label}
                </button>
              {/each}
            </div>
          {/if}
        </div>
        <div class="flex max-h-[104px] flex-wrap gap-1.5 overflow-y-auto pr-0.5 pb-1 sm:max-h-32">
          {#each visibleVendors as v (v.id)}
            <button
              type="button"
              aria-pressed={matchedVendorId === v.id}
              class="h-7 rounded-lg border px-2.5 text-xs whitespace-nowrap transition-colors max-md:min-h-9 pointer-coarse:min-h-9 {matchedVendorId === v.id
                ? 'border-accent bg-accent-soft font-medium text-accent-text'
                : 'border-line bg-raised text-ink-2 hover:border-line-strong hover:text-ink'}"
              onclick={() => applyVendor(v)}
            >
              {v.name}
            </button>
          {/each}
          <button
            type="button"
            aria-pressed={matchedVendorId === CUSTOM_VENDOR}
            class="h-7 rounded-lg border px-2.5 text-xs whitespace-nowrap transition-colors max-md:min-h-9 pointer-coarse:min-h-9 {matchedVendorId === CUSTOM_VENDOR
              ? 'border-accent bg-accent-soft font-medium text-accent-text'
              : 'border-line bg-raised text-ink-2 hover:border-line-strong hover:text-ink'}"
            onclick={selectCustom}
          >
            自定义
          </button>
        </div>
      </div>
    {/if}

    <div class="grid gap-3 md:grid-cols-2">
      <Field label="协议">
        <Select
          class="w-full"
          title="选择模型协议"
          value={selectedProtocol}
          options={PROTOCOLS.map(([value, info]) => ({ value, label: info.label }))}
          onchange={(v) => {
            selectedProtocol = v as ModelProtocol;
            clearProbe();
          }}
        />
      </Field>
      <Field label="名称">
        <input class="field" bind:value={name} placeholder="选填，默认使用模型名" />
      </Field>
    </div>

    <Field label="接口地址" group>
      <div class="flex gap-2">
        <input
          class="field min-w-0 flex-1"
          type="url"
          aria-label="接口地址"
          bind:value={base}
          spellcheck="false"
          placeholder="https://api.example.com/v1"
          oninput={() => {
            if (probeStatus?.tone === 'ok') probeStatus = null;
          }}
        />
        <button
          type="button"
          class="btn shrink-0"
          disabled={discovering || !base.trim()}
          onclick={() => void discover()}
        >
          <RefreshCw size={14} class={discovering ? 'animate-spin' : ''} />
          {discovering ? '拉取中…' : '拉取模型'}
        </button>
      </div>
      {#if probeStatus}
        <p
          class="mt-1.5 flex items-center gap-1.5 text-xs {probeStatus.tone === 'ok'
            ? 'text-ok-text'
            : probeStatus.tone === 'error'
              ? 'text-danger-text'
              : 'text-ink-2'}"
        >
          {#if probeStatus.tone === 'ok'}<CheckCircle2 size={13} class="shrink-0" />{/if}
          <span class="min-w-0 break-words">{probeStatus.text}</span>
        </p>
      {/if}
    </Field>

    <Field label="密钥">
      <input
        bind:this={keyInput}
        class="field"
        type="password"
        bind:value={key}
        autocomplete="off"
        placeholder={isEdit && hasKey
          ? '已保存，留空不修改'
          : isClone && source?.has_api_key
            ? '请重新填写密钥'
            : !requiresKey
              ? '本机服务可留空'
              : 'sk-...'}
      />
    </Field>

    <Field label="模型" group>
      <div class="flex gap-2">
        <input
          bind:this={modelInput}
          class="field min-w-0 flex-1"
          aria-label="模型"
          bind:value={model}
          spellcheck="false"
          placeholder={modelPlaceholder}
        />
        {#if discovered.length}
          <button
            type="button"
            class="btn shrink-0"
            onclick={() => {
              pickerOpen = !pickerOpen;
              if (pickerOpen) queueMicrotask(() => searchInput?.focus());
            }}
          >
            选择 ({discovered.length})
            <ChevronDown size={14} class="transition-transform {pickerOpen ? 'rotate-180' : ''}" />
          </button>
        {/if}
      </div>

      {#if pickerOpen && discovered.length}
        <div class="mt-2 overflow-hidden rounded-xl border border-line bg-raised shadow-sm">
          <div class="flex items-center gap-2 border-b border-line px-2.5 py-2">
            <Search size={14} class="shrink-0 text-ink-3" />
            <input
              bind:this={searchInput}
              class="min-w-0 flex-1 bg-transparent text-sm outline-none placeholder:text-ink-3"
              bind:value={modelSearch}
              placeholder="搜索模型名或系列…"
              spellcheck="false"
            />
            {#if modelSearch}
              <span class="text-xs text-ink-3 tabular-nums">{groupedModels.total}/{discovered.length}</span>
              <button
                type="button"
                class="rounded-sm p-0.5 text-ink-3 hover:bg-hover hover:text-ink"
                aria-label="清空搜索"
                onclick={() => {
                  modelSearch = '';
                  searchInput?.focus();
                }}
              >
                <X size={13} />
              </button>
            {/if}
          </div>
          <div class="max-h-56 overflow-y-auto">
            {#if !groupedModels.groups.length}
              <p class="px-3 py-4 text-center text-xs text-ink-3">未找到匹配的模型</p>
            {:else}
              {#each groupedModels.groups as section (section.group)}
                <div>
                  <div class="sticky top-0 z-10 border-b border-line/60 bg-sunken px-3 py-1 text-xs font-medium text-ink-3">
                    {section.group}
                  </div>
                  {#each section.items as m, __i (uniqueKey(m.id, __i))}
                    {const selected = $derived(model === m.id)}
                    {const mainLabel = $derived(m.label || m.display_name || m.id)}
                    <button
                      type="button"
                      class="flex w-full items-center gap-2 px-3 py-2 text-left text-sm transition-colors hover:bg-hover {selected
                        ? 'bg-accent-soft/60 text-accent-text'
                        : ''}"
                      onclick={() => pickModel(m)}
                    >
                      <div class="min-w-0 flex-1">
                        <div class="truncate font-medium">{mainLabel}</div>
                        {#if mainLabel !== m.id}
                          <div class="truncate font-mono text-xs text-ink-3">{m.id}</div>
                        {/if}
                      </div>
                      <div class="flex shrink-0 items-center gap-1">
                        {#if m.supports_vision}<Badge tone="info">看图</Badge>{/if}
                        {#if m.supports_reasoning}<Badge tone="success">思考</Badge>{/if}
                        {#if selected}<Check size={14} class="ml-0.5 text-accent-text" />{/if}
                      </div>
                    </button>
                  {/each}
                </div>
              {/each}
            {/if}
          </div>
        </div>
      {/if}
    </Field>

    <Field label="思考强度" group>
      <Segmented bind:value={thinking} options={THINKING_OPTIONS} label="思考强度" full />
    </Field>

    <div class="flex flex-wrap gap-x-6 gap-y-2 text-sm">
      <label class="flex items-center gap-2"><input type="checkbox" bind:checked={vision} />支持看图</label>
      <label class="flex items-center gap-2"><input type="checkbox" bind:checked={tools} />支持执行操作</label>
    </div>

    <details class="group">
      <summary class="flex min-h-9 cursor-pointer items-center text-sm text-ink-3 hover:text-ink">更多参数</summary>
      <div class="mt-3 grid grid-cols-3 gap-3">
        <Field label="最长回复"><input class="field" type="number" min="1" bind:value={maxTokens} /></Field>
        <Field label="随机程度"><input class="field" type="number" min="0" max="2" step="0.1" bind:value={temperature} /></Field>
        <Field label="超时（秒）"><input class="field" type="number" min="1" bind:value={timeout} /></Field>
        <div class="col-span-3">
          <Field label="附加请求头">
            <textarea
              class="field font-mono"
              rows="2"
              bind:value={headers}
              spellcheck="false"
              placeholder="每行一个：名称: 值"
            ></textarea>
          </Field>
        </div>
      </div>
    </details>
  </div>

  {#snippet footer()}
    {#if isEdit}
      <button type="button" class="btn btn-quiet mr-auto text-danger-text" disabled={saving} onclick={() => void handleDelete()}>
        删除
      </button>
    {/if}
    <button type="button" class="btn" disabled={saving} onclick={onclose}>取消</button>
    <button
      type="button"
      class="btn btn-primary"
      disabled={saving || !model.trim() || !base.trim()}
      onclick={() => void save()}
    >
      {saving ? '保存中…' : '保存并测试'}
    </button>
  {/snippet}
</Modal>
