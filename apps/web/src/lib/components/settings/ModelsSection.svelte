<script lang="ts">
  import Select from '$lib/components/ui/Select.svelte';
  import Copy from 'lucide-svelte/icons/copy';
  import { uniqueKey } from '$lib/utils/dedupe';
  import Pencil from 'lucide-svelte/icons/pencil';
  import Plus from 'lucide-svelte/icons/plus';
  import RefreshCw from 'lucide-svelte/icons/refresh-cw';
  import Trash2 from 'lucide-svelte/icons/trash-2';
  import { api, errorText, type CacheStats } from '$lib/api';
  import { data } from '$lib/stores/data.svelte';
  import { upsert } from '$lib/stores/resource.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import type { ModelProvider, ModelRoleRouting, ProviderCatalog } from '$lib/types';
  import { countText } from '$lib/utils/format';
  import { protocol, thinkingEffort } from '$lib/utils/labels';
  import LazyView from '../shell/LazyView.svelte';
  import Badge from '../ui/Badge.svelte';
  import InfoTip from '../ui/InfoTip.svelte';
  import State from '../ui/State.svelte';
  import Switch from '../ui/Switch.svelte';
  import { saveAssistant } from './save';
  import Section from './Section.svelte';

  const loadModelProviderModal = () => import('./ModelProviderModal.svelte');

  interface ModalState {
    mode: 'create' | 'edit' | 'clone';
    source: ModelProvider | null;
  }

  let modal = $state<ModalState | null>(null);
  let busy = $state<string | null>(null);
  let tests = $state<Record<string, { ok: boolean; text: string; extra?: string }>>({});
  let cacheStats = $state<CacheStats | null>(null);
  let catalog = $state<ProviderCatalog | null>(null);
  let catalogRefreshing = $state(false);

  const vendors = $derived(catalog?.vendors ?? []);

  const rateText = (rate: number) => (Number.isFinite(rate) ? `${Math.round(rate > 1 ? rate : rate * 100)}%` : '0%');
  const usageRatio = $derived(
    cacheStats && cacheStats.daily_limit_tokens > 0
      ? Math.min(100, Math.round((cacheStats.daily_used_tokens / cacheStats.daily_limit_tokens) * 100))
      : 0,
  );

  async function loadCacheStats() {
    try {
      cacheStats = await api.cacheStats();
    } catch {
      cacheStats = null;
    }
  }

  async function loadCatalog() {
    try {
      catalog = await api.modelCatalog();
    } catch {
      // 目录接口失败时保留当前数据或空列表，不阻断页面
    }
  }

  async function refreshCatalog() {
    catalogRefreshing = true;
    try {
      const res = await api.refreshModelCatalog();
      catalog = res.catalog;
      const changed = res.added_vendors + res.updated_vendors + res.added_rules + res.updated_rules;
      if (changed > 0) {
        ui.toast(
          `目录已更新：新增 ${res.added_vendors} 家厂商、更新 ${res.updated_vendors} 家；规则 +${res.added_rules}/更新 ${res.updated_rules}`,
          'success',
        );
      } else {
        ui.toast(`厂商目录已是最新（${res.catalog.vendors.length} 家）`, 'success');
      }
    } catch (e) {
      ui.toast(`更新失败，已保留本地目录：${errorText(e)}`, 'info');
    } finally {
      catalogRefreshing = false;
    }
  }

  $effect(() => {
    data.providers.ensure();
    data.assistant.ensure();
    void loadCacheStats();
    void loadCatalog();
  });

  const ROUTES: Array<{ key: Exclude<keyof ModelRoleRouting, 'daily_token_budget'>; label: string; tip?: string }> = [
    { key: 'assistant_provider_id', label: 'AI 助手' },
    { key: 'fast_filter_provider_id', label: '巡检初筛', tip: '巡检新帖时的第一轮判断，建议选低价、响应快的模型' },
    { key: 'deep_review_provider_id', label: '疑难复判', tip: '复核初筛存疑的内容，建议选能力更强的模型' },
    { key: 'vision_provider_id', label: '图片识别' },
    { key: 'fallback_provider_id', label: '备用模型' },
  ];

  const openCreate = () => {
    modal = { mode: 'create', source: null };
  };
  const openEdit = (p: ModelProvider) => {
    modal = { mode: 'edit', source: p };
  };
  const openClone = (p: ModelProvider) => {
    modal = { mode: 'clone', source: p };
  };

  async function toggleEnabled(p: ModelProvider, enabled: boolean) {
    busy = p.id;
    try {
      const saved = await api.updateModelProvider(p.id, {
        id: p.id,
        name: p.name,
        protocol: p.protocol,
        base_url: p.base_url,
        model_name: p.model_name,
        api_key: null,
        extra_headers: $state.snapshot(p.extra_headers) as Array<[string, string]>,
        supports_vision: p.supports_vision,
        supports_tools: p.supports_tools,
        thinking_effort: p.thinking_effort,
        max_tokens: p.max_tokens,
        temperature: p.temperature,
        timeout_secs: p.timeout_secs,
        enabled,
      });
      data.providers.value = upsert(data.providers.value, saved);
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      busy = null;
    }
  }

  function handleSaved(saved: ModelProvider) {
    data.providers.value = upsert(data.providers.value, saved);
    modal = null;
    void test(saved);
  }

  function handleDeleted(id: string) {
    data.providers.value = data.providers.value.filter((p) => p.id !== id);
    modal = null;
    void data.assistant.load();
  }

  async function test(p: ModelProvider) {
    busy = `test:${p.id}`;
    try {
      const r = await api.testModelProvider(p.id);
      if (r.ok) {
        const msg = r.url_corrected
          ? `连接成功 · ${r.latency_ms}ms，已自动校正地址为 ${r.resolved_base_url}`
          : `连接成功 · ${r.latency_ms}ms`;
        tests[p.id] = { ok: true, text: msg };
        ui.toast(msg, 'success');
        if (r.url_corrected) void data.providers.load();
      } else {
        const errText = r.error || r.reply || '连接失败';
        const extra =
          r.tried_urls.length > 0 && !errText.includes('已尝试')
            ? `已尝试：${r.tried_urls.join('、')}`
            : undefined;
        tests[p.id] = { ok: false, text: errText, extra };
        ui.toast(errText, 'danger');
      }
    } catch (e) {
      const errText = errorText(e);
      tests[p.id] = { ok: false, text: errText };
      ui.toast(errText, 'danger');
    } finally {
      busy = null;
    }
  }

  async function remove(id: string, name: string) {
    const { ok } = await ui.ask({
      title: `删除模型「${name}」？`,
      body: '已分配给它的场景将改用备用模型。',
      okLabel: '删除',
      danger: true,
    });
    if (!ok) return;
    try {
      await api.deleteProvider(id);
      handleDeleted(id);
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    }
  }
</script>

<Section title="模型">
  {#snippet action()}
    <div class="flex flex-wrap items-center gap-2">
      <button class="btn btn-quiet" disabled={catalogRefreshing} onclick={() => void refreshCatalog()}>
        <RefreshCw size={14} class={catalogRefreshing ? 'animate-spin' : ''} />
        {catalogRefreshing ? '更新中…' : '更新厂商目录'}
      </button>
      <button class="btn" onclick={openCreate}><Plus size={14} />添加模型</button>
    </div>
  {/snippet}
  {#if data.providers.error && !data.providers.value.length}
    <State compact text={data.providers.error} retry={() => data.providers.load()} />
  {:else if !data.providers.loaded}
    <State compact loading />
  {:else if !data.providers.value.length}
    <div class="card">
      <State compact text="暂未添加模型，添加后即可使用 AI 助手与自动巡检">
        <button class="btn btn-primary" onclick={openCreate}><Plus size={14} />添加模型</button>
      </State>
    </div>
  {:else}
    <ul class="card divide-y divide-line">
      {#each data.providers.value as p, __i (uniqueKey(p.id, __i))}
        {const result = $derived(tests[p.id])}
        <li class="flex flex-col gap-2 px-4 py-3 sm:flex-row sm:items-center sm:gap-3">
          <button class="min-w-0 w-full flex-1 text-left sm:w-auto {p.enabled ? '' : 'opacity-60'}" onclick={() => openEdit(p)}>
            <span class="flex flex-wrap items-center gap-1.5">
              <span class="min-w-0 break-words font-medium">{p.name}</span>
              {#if p.supports_vision}<Badge>看图</Badge>{/if}
              {#if p.thinking_effort && p.thinking_effort !== 'auto'}<Badge tone="info">思考：{thinkingEffort[p.thinking_effort]}</Badge>{/if}
              {#if !p.has_api_key && p.protocol !== 'ollama'}<Badge tone="warn">缺少密钥</Badge>{/if}
            </span>
            <span class="block break-all text-sm text-ink-3 sm:truncate">{protocol[p.protocol].label} · {p.model_name}</span>
            {#if result}
              <span class="block break-words text-xs {result.ok ? 'text-ok-text' : 'text-danger-text'}">{result.text}</span>
              {#if result.extra}
                <span class="block break-all text-xs text-ink-3">{result.extra}</span>
              {/if}
            {/if}
          </button>
          <div class="flex shrink-0 items-center justify-end gap-1 sm:justify-start">
            <button
              type="button"
              class="btn btn-quiet min-h-9"
              disabled={busy === `test:${p.id}`}
              onclick={() => void test(p)}
            >
              {busy === `test:${p.id}` ? '测试中…' : '测试'}
            </button>
            <button
              type="button"
              class="btn btn-quiet btn-icon min-h-9 min-w-9"
              aria-label="克隆 {p.name}"
              title="克隆"
              onclick={() => openClone(p)}
            >
              <Copy size={15} />
            </button>
            <button
              type="button"
              class="btn btn-quiet btn-icon min-h-9 min-w-9"
              aria-label="编辑 {p.name}"
              title="编辑"
              onclick={() => openEdit(p)}
            >
              <Pencil size={15} />
            </button>
            <button
              type="button"
              class="btn btn-quiet btn-icon min-h-9 min-w-9 text-ink-3 hover:text-danger-text"
              aria-label="删除 {p.name}"
              title="删除"
              onclick={() => void remove(p.id, p.name)}
            >
              <Trash2 size={15} />
            </button>
            <span class="ml-1 inline-flex min-h-9 items-center">
              <Switch checked={p.enabled} label="启用 {p.name}" onchange={(enabled) => void toggleEnabled(p, enabled)} />
            </span>
          </div>
        </li>
      {/each}
    </ul>
  {/if}
</Section>

{#if data.assistant.value}
  {const routing = $derived(data.assistant.value.routing)}
  {#snippet routingCard()}
    <div class="card divide-y divide-line">
      {#each ROUTES as route (route.key)}
        <div class="flex items-center gap-4 px-4 py-2.5 max-md:flex-col max-md:items-stretch max-md:gap-1.5">
          <div class="flex min-w-0 flex-1 items-center gap-1.5">
            <label for="route-{route.key}" class="truncate">{route.label}</label>
            {#if route.tip}<InfoTip text={route.tip} label="{route.label}说明" />{/if}
          </div>
          <Select
            id="route-{route.key}"
            class="w-48! max-md:w-full!"
            title={route.label}
            value={routing[route.key] ?? ''}
            options={[
              { value: '', label: '不指定' },
              ...data.providers.value
                .filter((p) => route.key !== 'vision_provider_id' || p.supports_vision)
                .map((p) => ({ value: p.id, label: p.name })),
            ]}
            onchange={(v) => void saveAssistant((c) => (c.routing[route.key] = String(v) || null))}
          />
        </div>
      {/each}
      <label class="flex items-center gap-4 px-4 py-2.5 max-md:flex-col max-md:items-stretch max-md:gap-1.5">
        <span class="min-w-0 flex-1">每日用量上限</span>
        <input class="field w-48! max-md:w-full!" type="number" min="0" step="10000" value={routing.daily_token_budget} placeholder="不限" onchange={(e) => { const n = Math.round(Number(e.currentTarget.value)); void saveAssistant((c) => (c.routing.daily_token_budget = n > 0 ? n : null)); }} />
      </label>
    </div>
  {/snippet}
  {#if data.providers.value.length > 0}
    <Section title="模型分配">
      {@render routingCard()}
    </Section>
  {:else}
    <details class="group mb-10">
      <summary class="flex cursor-pointer list-none items-center gap-2 py-1 text-sm font-medium text-ink-2 hover:text-ink">
        <span class="inline-block text-xs text-ink-3 transition-transform group-open:rotate-90">▸</span>
        模型分配
      </summary>
      <div class="mt-3">{@render routingCard()}</div>
    </details>
  {/if}
{/if}

{#if cacheStats}
  <Section title="今日用量与缓存">
    <div class="card flex flex-col gap-4 p-4">
      <div>
        <div class="flex flex-wrap items-baseline justify-between gap-2 text-sm">
          <span class="font-medium">今日用量</span>
          <span class="text-ink-2 tabular-nums">
            {countText(cacheStats.daily_used_tokens)}
            {#if cacheStats.daily_limit_tokens > 0} / {countText(cacheStats.daily_limit_tokens)}（{usageRatio}%）{:else} / 不限{/if}
            {#if cacheStats.utc_date}<span class="ml-1 text-xs text-ink-3">{cacheStats.utc_date}</span>{/if}
          </span>
        </div>
        {#if cacheStats.daily_limit_tokens > 0}
          <div class="mt-2 h-2 overflow-hidden rounded-full bg-sunken">
            <div
              class="h-full rounded-full transition-all {usageRatio >= 90 ? 'bg-danger' : usageRatio >= 75 ? 'bg-warn-text' : 'bg-accent'}"
              style:width="{usageRatio}%"
            ></div>
          </div>
        {/if}
      </div>
      <div class="grid grid-cols-3 gap-3 max-sm:grid-cols-1">
        <div class="rounded-lg bg-sunken px-3 py-2.5">
          <p class="flex items-center gap-1.5 text-xs text-ink-3">
            <span>提示词缓存</span>
            <InfoTip text="重复的吧规与系统提示自动命中缓存，减少重复计费" label="提示词缓存说明" />
          </p>
          <p class="mt-1 text-lg font-semibold tabular-nums">{rateText(cacheStats.prompt_cache_hit_rate)}</p>
          <p class="mt-0.5 text-xs text-ink-3 tabular-nums">缓存命中 {countText(cacheStats.cached_input_tokens)}</p>
        </div>
        <div class="rounded-lg bg-sunken px-3 py-2.5">
          <p class="flex items-center gap-1.5 text-xs text-ink-3">
            <span>判定结果缓存</span>
            <InfoTip text="遇到完全重复的内容时直接复用已有判定，不再重复调用模型" label="判定结果缓存说明" />
          </p>
          <p class="mt-1 text-lg font-semibold tabular-nums">{rateText(cacheStats.decision_cache_hit_rate)}</p>
          <p class="mt-0.5 text-xs text-ink-3 tabular-nums">命中 {countText(cacheStats.decision_cache_hits)} 次</p>
        </div>
        <div class="rounded-lg bg-sunken px-3 py-2.5">
          <p class="text-xs text-ink-3">贴吧内容缓存</p>
          <p class="mt-1 text-lg font-semibold tabular-nums">{rateText(cacheStats.read_cache_hit_rate)}</p>
          <p class="mt-0.5 text-xs text-ink-3 tabular-nums">命中 {countText(cacheStats.read_cache_hits)} 次</p>
        </div>
      </div>
    </div>
  </Section>
{/if}

{#if modal}
  <LazyView
    loader={loadModelProviderModal}
    fallback="none"
    props={{
      mode: modal.mode,
      source: modal.source,
      vendors,
      onsaved: handleSaved,
      ondeleted: handleDeleted,
      onclose: () => (modal = null),
    }}
  />
{/if}
