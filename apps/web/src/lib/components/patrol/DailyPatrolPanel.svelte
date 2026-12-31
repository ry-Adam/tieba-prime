<script lang="ts">
  import { untrack } from 'svelte';
  import { isImeComposing } from '$lib/utils/keyboard';
  import BookMarked from 'lucide-svelte/icons/book-marked';
  import ChevronRight from 'lucide-svelte/icons/chevron-right';
  import FlaskConical from 'lucide-svelte/icons/flask-conical';
  import Pause from 'lucide-svelte/icons/pause';
  import Play from 'lucide-svelte/icons/play';
  import Radar from 'lucide-svelte/icons/scan-search';
  import ShieldAlert from 'lucide-svelte/icons/shield-alert';
  import SlidersHorizontal from 'lucide-svelte/icons/sliders-horizontal';
  import { api, errorText } from '$lib/api';
  import TeachKnowledgeModal from '$lib/components/knowledge/TeachKnowledgeModal.svelte';
  import Badge from '$lib/components/ui/Badge.svelte';
  import Switch from '$lib/components/ui/Switch.svelte';
  import { data } from '$lib/stores/data.svelte';
  import { upsert } from '$lib/stores/resource.svelte';
  import { swrCache } from '$lib/stores/swr-cache';
  import { ui } from '$lib/stores/ui.svelte';
  import { workspace } from '$lib/stores/workspace.svelte';
  import type {
    Forum,
    KnowledgePacksResponse,
    ReplayForumResponse,
    ReplayItemResult,
    RulePreset,
    RuleScope,
  } from '$lib/types';
  import { uniqueKey } from '$lib/utils/dedupe';
  import { forumTitle, timeAgo } from '$lib/utils/format';

  let {
    lockedForum = null,
    refreshSeq = 0,
  }: {
    lockedForum?: Forum | null;
    refreshSeq?: number;
  } = $props();

  const SCOPES: { value: RuleScope; label: string }[] = [
    { value: 'forum_patrol', label: '吧务巡检' },
    { value: 'browse_control', label: '逛吧显示' },
    { value: 'interest_radar', label: '兴趣雷达' },
  ];

  let scope = $state<RuleScope>('forum_patrol');
  let selectedFid = $state<number>(0);
  let packsState = $state<KnowledgePacksResponse | null>(null);
  let packsLoading = $state(false);
  let packsError = $state<string | null>(null);
  let togglingPackId = $state<string | null>(null);
  let forumSummary = $state('');
  let savedSummary = $state('');
  let savingSummary = $state(false);

  let busyPatrol = $state(false);
  let busyGlobal = $state(false);
  let busyForumSwitch = $state(false);
  let busyReplay = $state(false);
  let replayResult = $state<ReplayForumResponse | null>(null);
  let replayError = $state<string | null>(null);

  let teachOpen = $state(false);
  let teachInitialInstruction = $state('');
  let teachInitialSample = $state('');

  const managedForums = $derived(data.managed);
  const effectiveFid = $derived(lockedForum ? lockedForum.fid : selectedFid);
  const activeForum = $derived(
    lockedForum ?? (effectiveFid > 0 ? data.forums.value.find((f) => f.fid === effectiveFid) ?? null : null),
  );
  const patrolPresets = $derived(data.presets.value.filter((p) => p.scope === (lockedForum ? 'forum_patrol' : scope)));
  const currentScope = $derived<RuleScope>(lockedForum ? 'forum_patrol' : scope);

  const globalPaused = $derived(data.patrolStatus?.paused ?? false);
  const breaker = $derived(
    effectiveFid > 0 ? data.patrolStatus?.circuit_breakers[String(effectiveFid)] ?? null : null,
  );
  const forumRuns = $derived.by(() => {
    const all = data.patrolStatus?.recent_runs ?? [];
    return (effectiveFid > 0 ? all.filter((r) => r.fid === effectiveFid) : all).slice(0, 6);
  });
  const corePacks = $derived((packsState?.packs ?? []).filter((p) => p.category === 'core'));
  const nichePacks = $derived((packsState?.packs ?? []).filter((p) => p.category === 'circle'));

  $effect(() => {
    data.forums.ensure();
    data.presets.ensure();
    void data.loadPatrolStatus();
  });

  // 同步外部跳转上下文（如从吧务工作台或逛吧点进来）
  $effect(() => {
    if (lockedForum) return;
    const reqScope = ui.rulesScope;
    const reqFid = ui.rulesForumFid;
    if (!reqScope && reqFid === null) return;
    untrack(() => {
      if (reqScope) scope = reqScope;
      if (reqFid !== null) selectedFid = reqFid;
      ui.rulesScope = null;
      ui.rulesForumFid = null;
    });
  });

  // 非锁定模式下，首次加载管辖贴吧后默认选中第一个管辖吧
  $effect(() => {
    if (lockedForum) return;
    if (!data.forums.loaded) return;
    const firstManaged = managedForums[0];
    untrack(() => {
      if (selectedFid === 0 && firstManaged) {
        selectedFid = firstManaged.fid;
      } else if (selectedFid > 0 && !data.forums.value.some((f) => f.fid === selectedFid)) {
        selectedFid = firstManaged?.fid ?? 0;
      }
    });
  });

  const packMemoKey = (fid: number) => `knowledgePacks:${fid > 0 ? fid : 'global'}`;
  let packsSeq = 0;

  async function loadPacks(fid: number, force = false) {
    const key = packMemoKey(fid);
    const scope = swrCache.scope;
    const cached = swrCache.peek<KnowledgePacksResponse>(key);
    if (cached) {
      packsState = cached;
      forumSummary = cached.forum_summary ?? '';
      savedSummary = cached.forum_summary ?? '';
      if (!force && swrCache.isFreshMemo(key)) {
        packsLoading = false;
        packsError = null;
        return;
      }
    }
    const mine = ++packsSeq;
    packsLoading = !cached;
    packsError = null;
    try {
      const res = await api.knowledgePacks(fid > 0 ? fid : undefined);
      if (mine !== packsSeq || swrCache.scope !== scope) return;
      packsState = res;
      forumSummary = res.forum_summary ?? '';
      savedSummary = res.forum_summary ?? '';
      swrCache.stash(key, res, scope);
    } catch (e) {
      if (mine !== packsSeq || swrCache.scope !== scope) return;
      packsError = errorText(e);
    } finally {
      if (mine === packsSeq) packsLoading = false;
    }
  }

  let lastRefreshSeq = 0;
  $effect(() => {
    const fid = effectiveFid;
    const nextRefresh = refreshSeq;
    untrack(() => {
      const isForced = nextRefresh > 0 && nextRefresh !== lastRefreshSeq;
      lastRefreshSeq = nextRefresh;
      replayResult = null;
      replayError = null;
      void loadPacks(fid, isForced);
      void data.loadPatrolStatus(isForced);
    });
  });

  async function toggleGlobalPatrol() {
    if (busyGlobal) return;
    busyGlobal = true;
    try {
      const nextPaused = !globalPaused;
      await api.setPatrolPaused(nextPaused);
      data.setPatrolPaused(nextPaused);
      ui.toast(nextPaused ? '已暂停全局自动巡检' : '已恢复全局自动巡检', 'success');
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      busyGlobal = false;
    }
  }

  async function resetBreaker() {
    if (!effectiveFid || busyGlobal) return;
    busyGlobal = true;
    try {
      await api.resetCircuitBreaker(effectiveFid);
      await data.loadPatrolStatus(true);
      ui.toast('已恢复本吧自动巡检', 'success');
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      busyGlobal = false;
    }
  }

  async function toggleForumPatrol(enabled: boolean) {
    if (!activeForum || busyForumSwitch) return;
    busyForumSwitch = true;
    try {
      const updated = await api.updateForum(activeForum.fid, { patrol_enabled: enabled });
      data.forums.value = data.forums.value.map((f) => (f.fid === updated.fid ? updated : f));
      if (enabled && globalPaused) {
        await api.setPatrolPaused(false);
        data.setPatrolPaused(false);
      }
      ui.toast(enabled ? `已开启「${forumTitle(activeForum.fname)}」自动巡检` : `已关闭「${forumTitle(activeForum.fname)}」自动巡检`, 'success');
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      busyForumSwitch = false;
    }
  }

  async function runPatrolNow() {
    if (!activeForum || busyPatrol) return;
    busyPatrol = true;
    try {
      const res = await api.triggerPatrol(activeForum.fid);
      ui.toast(
        `已巡检 ${res.scanned} 帖，${res.added ? `${res.added} 条进入待审箱` : '未发现违规'}`,
        'success',
        res.added ? { label: '去待审箱', run: () => workspace.openPage('inbox') } : undefined,
      );
      void data.loadPatrolStatus(true);
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      busyPatrol = false;
    }
  }

  async function selectOrTogglePreset(preset: RulePreset) {
    if (currentScope === 'forum_patrol' && activeForum) {
      const alreadyBound = activeForum.active_preset_id === preset.id;
      try {
        const updated = await api.updateForum(activeForum.fid, {
          active_preset_id: alreadyBound ? null : preset.id,
        });
        data.forums.value = data.forums.value.map((f) => (f.fid === updated.fid ? updated : f));
        if (!alreadyBound && !preset.enabled) {
          const saved = await api.savePreset({ ...$state.snapshot(preset), enabled: true, updated_at: new Date().toISOString() });
          data.presets.value = upsert(data.presets.value, saved);
        }
        ui.toast(alreadyBound ? '已取消绑定该策略包' : `已启用「${preset.name}」`, 'success');
      } catch (e) {
        ui.toast(errorText(e), 'danger');
      }
      return;
    }
    try {
      const saved = await api.savePreset({
        ...$state.snapshot(preset),
        enabled: !preset.enabled,
        updated_at: new Date().toISOString(),
      });
      data.presets.value = upsert(data.presets.value, saved);
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    }
  }

  async function togglePack(packId: string, enabled: boolean) {
    if (togglingPackId) return;
    togglingPackId = packId;
    try {
      packsState = await api.toggleKnowledgePack(packId, {
        fid: effectiveFid > 0 ? effectiveFid : null,
        enabled,
      });
      swrCache.stash(packMemoKey(effectiveFid), packsState);
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      togglingPackId = null;
    }
  }

  async function saveForumSummary() {
    if (!activeForum || savingSummary) return;
    const next = forumSummary.trim();
    if (next === savedSummary.trim()) return;
    savingSummary = true;
    try {
      const current = await api.getAnalysisProfile(activeForum.fid);
      await api.saveAnalysisProfile(activeForum.fid, {
        ...current,
        fid: activeForum.fid,
        fname: current.fname || activeForum.fname,
        forum_summary: next,
        updated_at: new Date().toISOString(),
      });
      savedSummary = next;
      swrCache.forget(packMemoKey(effectiveFid));
      ui.toast('本吧一句话理解已保存', 'success');
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      savingSummary = false;
    }
  }

  async function runReplay20() {
    if (!activeForum || busyReplay) return;
    const bound =
      (activeForum.active_preset_id
        ? data.presets.value.find((p) => p.id === activeForum.active_preset_id)
        : null) ??
      data.presets.value.find((p) => p.scope === 'forum_patrol' && p.enabled) ??
      data.presets.value.find((p) => p.scope === 'forum_patrol');
    if (!bound) {
      ui.toast('请先在下方选择一个巡检策略包', 'info');
      return;
    }
    busyReplay = true;
    replayError = null;
    try {
      replayResult = await api.replayForum({
        fid: activeForum.fid,
        forum_name: activeForum.fname,
        preset_id: bound.id,
        preset_override: $state.snapshot(bound),
        baseline_preset_id: null,
        baseline_preset_override: null,
        limit: 20,
        run_model_for_changed: false,
        max_model_calls: 0,
        items: [],
      });
    } catch (e) {
      replayError = errorText(e);
    } finally {
      busyReplay = false;
    }
  }

  function openTeach(instruction = '', sample = '') {
    teachInitialInstruction = instruction;
    teachInitialSample = sample;
    teachOpen = true;
  }

  function openNormalDiscussionTeach(item: ReplayItemResult) {
    const snippet = [item.thread_title, item.content_preview].filter(Boolean).join('\n').slice(0, 260);
    openTeach('这条属于本吧正常讨论，不是违规内容，请记住不要误判。', snippet);
  }

  function openAdvanced(opts?: {
    scope?: RuleScope;
    section?: 'presets' | 'lore' | 'cleaners' | 'test';
    presetId?: string;
    packId?: string;
  }) {
    ui.rulesAdvancedFocus = {
      scope: opts?.scope ?? currentScope,
      section: opts?.section ?? 'presets',
      presetId: opts?.presetId,
      packId: opts?.packId,
      fid: effectiveFid > 0 ? effectiveFid : undefined,
    };
    workspace.openPage('rules_advanced');
  }

  const replayHits = $derived(
    (replayResult?.items ?? []).filter(
      (item) => item.candidate_action !== 'none' && item.candidate_action !== 'pass',
    ),
  );
</script>

<div class="mx-auto max-w-[820px] space-y-5 px-5 pt-4 pb-[calc(32px+env(safe-area-inset-bottom))] max-md:px-4" data-testid="daily-patrol-panel">
  <!-- 1. 顶部极简基础控制栏 -->
  <section class="rounded-2xl border border-line bg-panel p-4">
    <div class="flex flex-wrap items-center gap-2.5">
      {#if !lockedForum}
        <select
          class="field h-8 w-auto min-w-[144px] px-2.5 text-sm font-medium"
          aria-label="选择贴吧"
          data-testid="rules-forum-select"
          value={selectedFid}
          onchange={(e) => (selectedFid = Number((e.currentTarget as HTMLSelectElement).value))}
        >
          {#each managedForums as f (f.fid)}
            <option value={f.fid}>{forumTitle(f.fname)}</option>
          {/each}
          <option value={0}>全局默认</option>
        </select>
      {:else}
        <h2 class="text-sm font-semibold text-ink">{forumTitle(lockedForum.fname)}</h2>
      {/if}

      {#if data.patrolStatus}
        {const activePatrolCount = $derived(data.patrolStatus.active_patrol_forums ?? managedForums.filter((f) => f.patrol_enabled).length)}
        <Badge tone={globalPaused ? 'warn' : activePatrolCount > 0 ? 'success' : 'neutral'}>
          {data.patrolGlobalLabel()}
        </Badge>
        {#if globalPaused || activePatrolCount > 0}
          <button
            type="button"
            class="btn btn-quiet h-7 gap-1 px-2 text-xs max-md:h-9 pointer-coarse:h-9"
            disabled={busyGlobal}
            onclick={() => void toggleGlobalPatrol()}
          >
            {#if globalPaused}
              <Play size={12} />恢复自动巡检
            {:else}
              <Pause size={12} />暂停自动巡检
            {/if}
          </button>
        {/if}
      {/if}

      {#if activeForum}
        <div class="ml-auto flex items-center gap-2 text-xs text-ink-2">
          <span>自动巡检</span>
          <Switch
            checked={activeForum.patrol_enabled}
            disabled={busyForumSwitch}
            label="自动巡检开关"
            onchange={(on) => void toggleForumPatrol(on)}
          />
        </div>
      {/if}
    </div>

    {#if breaker?.tripped}
      <div class="mt-3 flex flex-wrap items-center gap-2 rounded-xl bg-warn-soft/70 px-3 py-2 text-xs text-warn-text">
        <ShieldAlert size={14} class="shrink-0" />
        <span class="min-w-0 flex-1">保护机制已触发：已连续自动操作 {breaker.count} 次，暂缓执行</span>
        <button
          type="button"
          class="btn h-7 px-2.5 text-xs max-md:h-9 pointer-coarse:h-9"
          disabled={busyGlobal}
          onclick={() => void resetBreaker()}
        >
          恢复运行
        </button>
      </div>
    {/if}

    <div class="mt-3 flex flex-wrap items-center gap-2">
      {#if activeForum}
        <button
          type="button"
          class="btn btn-primary h-8 gap-1.5 px-3 text-xs"
          disabled={busyPatrol}
          data-testid="patrol-run-now-btn"
          onclick={() => void runPatrolNow()}
        >
          <Radar size={13} />
          <span>{busyPatrol ? '巡检中…' : '立即巡检一次'}</span>
        </button>
        <button
          type="button"
          class="btn h-8 gap-1.5 px-3 text-xs"
          disabled={busyReplay}
          data-testid="patrol-replay-20-btn"
          onclick={() => void runReplay20()}
        >
          <FlaskConical size={13} />
          <span>{busyReplay ? '试跑中…' : '最近 20 帖试跑'}</span>
        </button>
      {/if}
      <button
        type="button"
        class="btn h-8 gap-1.5 px-3 text-xs"
        data-testid="open-teach-modal-btn"
        onclick={() => openTeach()}
      >
        <BookMarked size={13} />
        <span>教 AI 一句</span>
      </button>
      <button
        type="button"
        class="btn btn-quiet ml-auto h-8 gap-1 px-2.5 text-xs text-ink-2"
        data-testid="open-rules-advanced"
        onclick={() => openAdvanced()}
      >
        <SlidersHorizontal size={13} />
        <span>高级编辑</span>
        <ChevronRight size={13} />
      </button>
    </div>
  </section>

  <!-- 2. 可选策略包列表 -->
  <section class="space-y-2.5">
    <div class="flex flex-wrap items-center justify-between gap-2 px-1">
      <h3 class="text-xs font-semibold text-ink-2">策略包</h3>
      {#if !lockedForum}
        <div class="inline-flex rounded-lg border border-line bg-sunken/70 p-0.5" role="radiogroup" aria-label="策略场景">
          {#each SCOPES as item (item.value)}
            <button
              type="button"
              role="radio"
              aria-checked={scope === item.value}
              class="h-6 rounded-md px-2 text-xs transition-colors max-md:min-h-9 pointer-coarse:min-h-9 {scope === item.value
                ? 'bg-panel font-medium text-ink shadow-xs'
                : 'text-ink-3 hover:text-ink'}"
              onclick={() => (scope = item.value)}
            >
              {item.label}
            </button>
          {/each}
        </div>
      {/if}
    </div>

    <div class="divide-y divide-line overflow-hidden rounded-2xl border border-line bg-panel">
      {#each patrolPresets as preset, __i (uniqueKey(preset.id, __i))}
        {const isSelected = $derived(
          currentScope === 'forum_patrol' && activeForum
            ? activeForum.active_preset_id === preset.id || (!activeForum.active_preset_id && preset.enabled)
            : preset.enabled,
        )}
        <div class="flex items-center gap-3 px-4 py-2.5">
          <Switch
            checked={isSelected}
            label="启用策略包 {preset.name}"
            onchange={() => void selectOrTogglePreset(preset)}
          />
          <div class="min-w-0 flex-1">
            <div class="flex flex-wrap items-center gap-1.5">
              <span class="truncate text-sm font-medium text-ink">{preset.name}</span>
              {#if currentScope === 'forum_patrol' && preset.dry_run}
                <Badge tone="warn">演练中</Badge>
              {:else if isSelected}
                <Badge tone="success">生效中</Badge>
              {:else}
                <Badge>未启用</Badge>
              {/if}
            </div>
          </div>
          <button
            type="button"
            class="-mr-1.5 inline-flex min-h-8 shrink-0 items-center gap-0.5 rounded-lg px-2 text-xs text-ink-3 transition-colors hover:bg-hover hover:text-ink"
            onclick={() => openAdvanced({ scope: currentScope, section: 'presets', presetId: preset.id })}
          >
            <span>去编辑</span>
            <ChevronRight size={13} />
          </button>
        </div>
      {:else}
        <div class="flex items-center justify-between px-4 py-3 text-xs text-ink-3">
          <span>暂无策略包</span>
          <button
            type="button"
            class="text-accent-text hover:underline"
            onclick={() => openAdvanced({ scope: currentScope, section: 'presets' })}
          >
            前往高级编辑创建 ›
          </button>
        </div>
      {/each}
    </div>
  </section>

  <!-- 3. 可选黑话与语境词库包（巡检 / 分析 / AI 助手三端同源） -->
  <section class="space-y-2.5" data-testid="knowledge-packs-section">
    <div class="flex items-center justify-between px-1">
      <h3 class="text-xs font-semibold text-ink-2">黑话与语境词库</h3>
      <button
        type="button"
        class="-mr-1.5 inline-flex min-h-8 items-center gap-0.5 rounded-lg px-2 text-xs text-ink-3 transition-colors hover:bg-hover hover:text-ink"
        onclick={() => openAdvanced({ section: 'lore' })}
      >
        <span>逐条管理</span>
        <ChevronRight size={13} />
      </button>
    </div>

    {#if packsError}
      <div class="rounded-xl border border-line bg-panel px-4 py-3 text-xs text-danger-text">{packsError}</div>
    {:else if packsLoading && !packsState}
      <div class="grid gap-2 sm:grid-cols-2">
        {#each [0, 1, 2, 3] as idx (idx)}
          <div class="h-12 animate-pulse rounded-xl border border-line bg-panel"></div>
        {/each}
      </div>
    {:else if packsState}
      <div class="grid gap-2 sm:grid-cols-2">
        {#each [...corePacks, ...nichePacks] as pack (pack.id)}
          <div
            class="flex items-center gap-2.5 rounded-xl border border-line bg-panel px-3.5 py-2.5"
            data-testid={`knowledge-pack-${pack.id}`}
          >
            <button
              type="button"
              class="min-w-0 flex-1 text-left"
              onclick={() => openAdvanced({ section: 'lore', packId: pack.id })}
            >
              <div class="flex flex-wrap items-center gap-1.5">
                <span class="truncate text-sm font-medium text-ink">{pack.name}</span>
                <Badge>{pack.entry_count} 条</Badge>
                {#if pack.modified_count > 0}
                  <Badge tone="accent">已改 {pack.modified_count}</Badge>
                {/if}
              </div>
            </button>
            <Switch
              checked={pack.enabled}
              disabled={togglingPackId === pack.id}
              label="启用词库包 {pack.name}"
              onchange={(on) => void togglePack(pack.id, on)}
            />
          </div>
        {/each}
      </div>

      <!-- 本吧一句话理解 + 本吧专属词条计数 -->
      <div class="flex flex-wrap items-center gap-2 rounded-xl border border-line bg-panel px-3.5 py-2.5">
        {#if activeForum}
          <input
            type="text"
            class="field h-8 min-w-[200px] flex-1 px-2.5 text-xs"
            bind:value={forumSummary}
            disabled={savingSummary}
            data-testid="forum-summary-input"
            placeholder="本吧一句话理解（例如：二手硬件交流吧，正常出物与询价不算引流）"
            aria-label="本吧一句话理解"
            onblur={() => void saveForumSummary()}
            onkeydown={(e) => {
              if (e.key === 'Enter' && !isImeComposing(e)) void saveForumSummary();
            }}
          />
          {#if forumSummary.trim() !== savedSummary.trim()}
            <button
              type="button"
              class="btn btn-primary h-8 px-2.5 text-xs"
              disabled={savingSummary}
              onclick={() => void saveForumSummary()}
            >
              {savingSummary ? '保存中…' : '保存'}
            </button>
          {/if}
        {/if}
        <button
          type="button"
          class="inline-flex h-7 items-center gap-1 rounded-full bg-sunken px-2.5 text-xs text-ink-2 hover:bg-hover max-md:h-9 pointer-coarse:h-9"
          onclick={() => openAdvanced({ section: 'lore' })}
        >
          <span>{activeForum ? `本吧专属词条 ${packsState.forum_entry_count} 条` : `自定义词条 ${packsState.forum_entry_count} 条`}</span>
        </button>
        <button
          type="button"
          class="btn btn-quiet h-7 gap-1 px-2 text-xs text-accent-text max-md:h-9 pointer-coarse:h-9"
          onclick={() => openTeach()}
        >
          <BookMarked size={12} />
          <span>教 AI 一句</span>
        </button>
      </div>
    {/if}
  </section>

  <!-- 4. 试跑结果与近期巡检记录 -->
  {#if replayError}
    <section class="rounded-xl border border-line bg-panel px-4 py-3 text-xs text-danger-text" role="alert">
      {replayError}
    </section>
  {/if}

  {#if replayResult}
    <section class="space-y-2 rounded-2xl border border-line bg-panel p-4" data-testid="patrol-replay-results">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <h3 class="text-xs font-semibold text-ink">
          最近 {replayResult.summary.total_items} 帖试跑结果
        </h3>
        <span class="text-xs text-ink-3 tabular-nums">
          命中 {replayHits.length} 条 · 待审 {replayResult.summary.review_count} 条
        </span>
      </div>
      {#if replayHits.length > 0}
        <ul class="divide-y divide-line">
          {#each replayHits as item, __i (uniqueKey(item.tid, __i))}
            <li class="flex flex-wrap items-start gap-2.5 py-2.5">
              <div class="min-w-0 flex-1">
                <p class="truncate text-xs font-medium text-ink">{item.thread_title || '无标题'}</p>
                {#if item.content_preview}
                  <p class="mt-0.5 line-clamp-2 text-xs text-ink-2">{item.content_preview}</p>
                {/if}
                {#if item.candidate_reason}
                  <p class="mt-0.5 text-[11px] text-ink-3">{item.candidate_reason}</p>
                {/if}
              </div>
              <button
                type="button"
                class="btn h-7 shrink-0 px-2.5 text-xs max-md:h-9 pointer-coarse:h-9"
                data-testid="replay-normal-discussion-btn"
                onclick={() => openNormalDiscussionTeach(item)}
              >
                这是正常讨论
              </button>
            </li>
          {/each}
        </ul>
      {:else}
        <p class="text-xs text-ink-3">最近 {replayResult.summary.total_items} 帖均未触发规则命中</p>
      {/if}
    </section>
  {/if}

  {#if forumRuns.length > 0}
    <section class="space-y-2">
      <h3 class="px-1 text-xs font-semibold text-ink-2">最近巡检记录</h3>
      <ul class="divide-y divide-line overflow-hidden rounded-2xl border border-line bg-panel">
        {#each forumRuns as run, __i (uniqueKey(`${run.fid}-${run.started_at}`, __i))}
          <li class="flex flex-wrap items-center gap-2 px-4 py-2 text-xs">
            <span class="font-medium text-ink">{forumTitle(data.forum(run.fid)?.fname ?? `fid:${run.fid}`)}</span>
            <span class="text-ink-2 tabular-nums">扫描 {run.scanned_threads} 帖</span>
            <Badge tone={run.queued_reviews > 0 ? 'warn' : 'neutral'}>待审 {run.queued_reviews}</Badge>
            {#if run.status && run.status !== 'ok'}<span class="truncate text-danger-text">{run.status}</span>{/if}
            <span class="ml-auto text-[11px] text-ink-3 tabular-nums">{timeAgo(run.started_at)}</span>
          </li>
        {/each}
      </ul>
    </section>
  {/if}
</div>

{#if teachOpen}
  <TeachKnowledgeModal
    fid={effectiveFid > 0 ? effectiveFid : null}
    fname={activeForum?.fname ?? ''}
    initialInstruction={teachInitialInstruction}
    initialSampleText={teachInitialSample}
    onclose={() => (teachOpen = false)}
    onsaved={(_saved, updatedSummary) => {
      if (typeof updatedSummary === 'string') {
        forumSummary = updatedSummary;
        savedSummary = updatedSummary;
      }
      swrCache.forget(packMemoKey(effectiveFid));
      void loadPacks(effectiveFid, true);
    }}
  />
{/if}
