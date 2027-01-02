<script lang="ts">
  import Select from '$lib/components/ui/Select.svelte';
  import { untrack } from 'svelte';
  import { uniqueKey } from '$lib/utils/dedupe';
  import ArrowRight from 'lucide-svelte/icons/arrow-right';
  import BookMarked from 'lucide-svelte/icons/book-marked';
  import RefreshCw from 'lucide-svelte/icons/refresh-cw';
  import Sparkles from 'lucide-svelte/icons/sparkles';
  import { api, errorText } from '$lib/api';
  import ForumAnalysisProfileModal from '$lib/components/forum/ForumAnalysisProfileModal.svelte';
  import TeachKnowledgeModal from '$lib/components/knowledge/TeachKnowledgeModal.svelte';
  import Badge from '$lib/components/ui/Badge.svelte';
  import { data } from '$lib/stores/data.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import { workspace } from '$lib/stores/workspace.svelte';
  import type {
    AnalysisHintLevel,
    Forum,
    ForumAnalysisProfile,
    HistoryAnalysisResult,
  } from '$lib/types';
  import { forumTitle, timeAgo } from '$lib/utils/format';

  let {
    portrait,
  }: {
    portrait: string;
  } = $props();

  const activeForumFid = $derived(
    workspace.active?.kind === 'forum' ? workspace.active.fid : 0,
  );

  let profiles = $state<ForumAnalysisProfile[]>([]);
  let selectedFid = $state<number>(0);
  let quickResult = $state<HistoryAnalysisResult | null>(null);
  let deepResult = $state<HistoryAnalysisResult | null>(null);
  let quickLoading = $state(false);
  let deepLoading = $state(false);
  let quickError = $state<string | null>(null);
  let deepError = $state<string | null>(null);
  let profileModalOpen = $state(false);
  let teachModalOpen = $state(false);
  let teachSampleText = $state('');

  function openTeachModal() {
    teachSampleText = (activeResult?.evidences ?? [])
      .slice(0, 2)
      .map((ev) => ev.snippet)
      .filter(Boolean)
      .join('\n');
    teachModalOpen = true;
  }
  let seq = 0;

  const activeResult = $derived(deepResult ?? quickResult);
  const selectedProfile = $derived(profiles.find((p) => p.fid === selectedFid) ?? null);
  const isGeneralMode = $derived(
    !selectedProfile ||
      !selectedProfile.enabled ||
      !selectedProfile.dimensions.some((d) => d.enabled),
  );
  const targetForum = $derived<Forum | null>(
    selectedFid > 0 ? (data.forum(selectedFid) ?? data.managed.find((f) => f.fid === selectedFid) ?? null) : null,
  );

  const hintMeta = $derived.by<{ label: string; tone: 'neutral' | 'warn' | 'accent' | 'danger' | 'success' }>(() => {
    const level: AnalysisHintLevel | undefined = activeResult?.overall_hint;
    switch (level) {
      case 'high':
        return { label: '需重点核实', tone: 'danger' };
      case 'medium':
        return { label: '存在关联线索', tone: 'warn' };
      case 'low':
        return { label: '轻微关联线索', tone: 'accent' };
      case 'none':
      default:
        return { label: '未见明显异常线索', tone: 'success' };
    }
  });

  const noModelConfigured = $derived(
    !!deepError && /模型|provider|api.?key|未配置|密钥/i.test(deepError),
  );

  function openProfileConfig() {
    if (targetForum) {
      profileModalOpen = true;
      return;
    }
    if (selectedFid > 0) {
      const label = scopeOptions.find((o) => o.fid === selectedFid)?.label ?? forumTitle(activeResult?.fname ?? '');
      ui.dismissForNavigation();
      workspace.openForum(selectedFid, label);
      ui.toast('已切换到对应贴吧，可在顶栏打开专属口径设置', 'info');
    }
  }

  async function refreshProfiles() {
    try {
      profiles = await api.listAnalysisProfiles();
    } catch {
      profiles = [];
    }
  }

  async function runQuick(fid: number, forceRefresh = false) {
    const mine = ++seq;
    quickLoading = true;
    quickError = null;
    try {
      const res = await api.runHistoryAnalysisQuick(portrait, {
        fid,
        force_refresh: forceRefresh,
      });
      if (mine !== seq) return;
      quickResult = res;
    } catch (e) {
      if (mine !== seq) return;
      quickError = errorText(e);
    } finally {
      if (mine === seq) quickLoading = false;
    }
  }

  async function runDeep(forceRefresh = false) {
    if (deepLoading) return;
    const mine = seq;
    deepLoading = true;
    deepError = null;
    try {
      const res = await api.runHistoryAnalysisDeep(portrait, {
        fid: selectedFid,
        force_refresh: forceRefresh,
      });
      if (mine !== seq) return;
      deepResult = res;
    } catch (e) {
      if (mine !== seq) return;
      deepError = errorText(e);
    } finally {
      if (mine === seq) deepLoading = false;
    }
  }

  function handleScopeChange(nextFid: number) {
    selectedFid = nextFid;
    deepResult = null;
    deepError = null;
    void runQuick(nextFid, false);
  }

  $effect(() => {
    const currentPortrait = portrait;
    const initialFid = activeForumFid;
    untrack(() => {
      selectedFid = initialFid;
      quickResult = null;
      deepResult = null;
      quickError = null;
      deepError = null;
      void refreshProfiles();
      void runQuick(initialFid, false);
    });
    void currentPortrait;
  });

  const scopeOptions = $derived.by(() => {
    // eslint-disable-next-line svelte/prefer-svelte-reactivity -- local dedupe Map inside $derived.by
    const map = new Map<number, string>();
    map.set(0, '通用分析');
    for (const f of data.managed) map.set(f.fid, forumTitle(f.fname));
    for (const p of profiles) {
      if (p.fid > 0 && !map.has(p.fid)) map.set(p.fid, forumTitle(p.fname));
    }
    if (activeForumFid > 0 && !map.has(activeForumFid)) {
      const f = data.forum(activeForumFid);
      if (f) map.set(f.fid, forumTitle(f.fname));
    }
    return Array.from(map.entries()).map(([fid, label]) => ({ fid, label }));
  });
</script>

<section class="rounded-xl border border-line bg-bg/50 p-3.5 space-y-3" data-testid="history-analysis-card">
  <!-- 标题与口径范围 -->
  <div class="flex flex-wrap items-center justify-between gap-2">
    <div class="flex items-center gap-1.5">
      <Sparkles size={14} class="text-accent-text" />
      <h3 class="text-xs font-semibold text-ink">历史分析</h3>
      {#if activeResult}
        <Badge tone={activeResult.layer === 'llm_assisted' ? 'accent' : 'neutral'}>
          {activeResult.layer === 'llm_assisted' ? '深度分析' : isGeneralMode ? '通用速览' : '口径速览'}
        </Badge>
      {/if}
    </div>
    <Select
      class="h-7 w-auto min-w-[120px] px-2 text-[11px]"
      ariaLabel="选择分析范围"
      title="选择分析范围"
      value={selectedFid}
      options={scopeOptions.map((opt) => ({ value: opt.fid, label: opt.label }))}
      onchange={(v) => handleScopeChange(Number(v))}
    />
  </div>

  <!-- 操作区：刷新结构化深度分析（如需自由提问请直接点资料页顶栏 AI 助手） -->
  <div class="flex flex-wrap items-center gap-2">
    <button
      type="button"
      class="btn h-9 gap-1.5 px-3 text-xs"
      disabled={deepLoading}
      data-testid="history-refresh-deep-btn"
      onclick={() => void runDeep(true)}
    >
      <RefreshCw size={13} class={deepLoading ? 'animate-spin' : ''} />
      <span>{deepLoading ? '分析中…' : '刷新深度分析'}</span>
    </button>
  </div>

  {#if quickLoading && !activeResult}
    <div class="space-y-2 py-2" aria-busy="true">
      <div class="h-3.5 w-28 animate-pulse rounded-sm bg-sunken"></div>
      <div class="h-12 w-full animate-pulse rounded-lg bg-sunken"></div>
    </div>
  {:else if quickError && !activeResult}
    <div class="rounded-lg border border-line bg-panel px-3 py-2.5 text-xs text-ink-2">
      <p>{quickError}</p>
      <button type="button" class="link mt-1 text-[11px]" onclick={() => void runQuick(selectedFid, true)}>
        重试分析
      </button>
    </div>
  {:else if activeResult}
    <div class="space-y-2.5">
      <div class="flex flex-wrap items-center gap-1.5">
        <Badge tone={hintMeta.tone}>{hintMeta.label}</Badge>
        {#if activeResult.cached}
          <span class="text-[11px] text-ink-3">已缓存</span>
        {/if}
        {#if activeResult.analyzed_at}
          <span class="ml-auto text-[11px] text-ink-3 tabular-nums">{timeAgo(activeResult.analyzed_at)}</span>
        {/if}
      </div>

      {#if activeResult.summary}
        <p class="text-xs leading-relaxed text-ink-2">{activeResult.summary}</p>
      {/if}

      {#if activeResult.dimension_scores.length > 0}
        <div class="grid gap-1.5">
          {#each activeResult.dimension_scores as d, __i (uniqueKey(d.dimension_id, __i))}
            <div class="rounded-lg border border-line/60 bg-panel/70 px-2.5 py-2 space-y-0.5">
              <div class="flex items-center justify-between text-[11px]">
                <span class="font-medium text-ink">{d.label}</span>
                <span class="text-ink-3 tabular-nums">
                  {d.dimension_id === 'general_forums'
                    ? `${d.hit_count} 个吧`
                    : d.dimension_id === 'general_activity'
                      ? `${d.hit_count} 条采样`
                      : d.dimension_id === 'general_signals'
                        ? d.hit_count === 0
                          ? '未见异常'
                          : `${d.hit_count} 条线索`
                        : `${d.hit_count} 次命中 · ${d.score.toFixed(1)}`}
                </span>
              </div>
              {#if d.matched_keywords.length > 0}
                <p class="text-[11px] leading-snug text-ink-2">{d.matched_keywords.join('、')}</p>
              {/if}
            </div>
          {/each}
        </div>
      {/if}

      {#if activeResult.exempted_notes.length > 0}
        <div class="rounded-lg bg-ok-soft/40 px-2.5 py-1.5 text-[11px] text-ok-text">
          已排除正常语境：{activeResult.exempted_notes.join('；')}
        </div>
      {/if}

      {#if activeResult.matched_slang_notes && activeResult.matched_slang_notes.length > 0}
        <details class="rounded-lg border border-line/70 bg-panel/70 px-2.5 py-2" data-testid="history-slang-notes">
          <summary class="flex cursor-pointer items-center gap-1.5 text-[11px] font-medium text-ink-2">
            <span>命中的黑话与本吧语境（{activeResult.matched_slang_notes.length}）</span>
          </summary>
          <ul class="mt-2 space-y-1.5">
            {#each activeResult.matched_slang_notes as note, __i (uniqueKey(note.title, __i))}
              <li class="rounded-md bg-sunken/50 px-2 py-1.5 text-[11px]">
                <div class="flex flex-wrap items-center gap-1.5">
                  <span class="font-medium text-ink">{note.title}</span>
                  <Badge tone={note.scope === 'forum' ? 'accent' : 'neutral'}>
                    {note.scope === 'forum' ? '本吧专属' : '内置词库'}
                  </Badge>
                </div>
                <p class="mt-0.5 leading-snug text-ink-2">{note.content}</p>
              </li>
            {/each}
          </ul>
        </details>
      {/if}

      {#if activeResult.evidences.length > 0}
        <div class="space-y-1.5 border-t border-line pt-2.5">
          <h4 class="text-[11px] font-medium text-ink-3">代表性言论摘录（{activeResult.evidences.length}）</h4>
          <ul class="space-y-1.5">
            {#each activeResult.evidences.slice(0, 5) as ev, i (uniqueKey(`${ev.tid}-${ev.pid ?? i}`, i))}
              <li class="rounded-lg border border-line/70 bg-panel px-2.5 py-2 text-[11px]">
                <p class="leading-relaxed text-ink">“{ev.snippet}”</p>
                <div class="mt-1 flex flex-wrap items-center gap-1.5 text-ink-3">
                  {#if ev.fname}
                    <span>{forumTitle(ev.fname)}</span>
                  {/if}
                  {#if ev.created_at > 0}
                    <span>· {timeAgo(ev.created_at)}</span>
                  {/if}
                  {#if ev.matched_terms.length > 0}
                    <span>· {ev.matched_terms.join('、')}</span>
                  {/if}
                </div>
              </li>
            {/each}
          </ul>
        </div>
      {/if}

      <div class="flex flex-wrap items-center justify-between gap-2">
        <p class="text-[11px] text-ink-3">
          基于近期 {activeResult.sampled_posts} 条公开互动，仅供参考
        </p>
        <button
          type="button"
          class="inline-flex items-center gap-1 text-[11px] text-ink-3 transition-colors hover:text-accent-text"
          data-testid="history-teach-btn"
          onclick={openTeachModal}
        >
          <BookMarked size={12} />
          <span>纠正理解</span>
        </button>
      </div>
    </div>
  {/if}

  {#if deepError}
    <div class="rounded-lg border border-warn/35 bg-warn-soft/40 px-3 py-2 text-[11px] text-warn-text">
      {#if noModelConfigured}
        <span>暂未配置可用分析模型，当前已保留通用速览结果。</span>
        <button type="button" class="link ml-1" onclick={() => { ui.dismissForNavigation(); workspace.openSettings('models'); }}>去设置配置</button>
      {:else}
        <span>{deepError}</span>
      {/if}
    </div>
  {/if}

  {#if isGeneralMode && selectedFid > 0}
    <div class="flex items-center justify-end border-t border-line/60 pt-2">
      <button
        type="button"
        class="inline-flex items-center gap-1 text-[11px] text-ink-3 transition-colors hover:text-accent-text"
        onclick={openProfileConfig}
      >
        <span>定制本吧专属口径</span>
        <ArrowRight size={12} />
      </button>
    </div>
  {/if}
</section>

{#if profileModalOpen && targetForum}
  <ForumAnalysisProfileModal
    forum={targetForum}
    onclose={() => {
      profileModalOpen = false;
      void refreshProfiles().then(() => runQuick(selectedFid, true));
    }}
  />
{/if}

{#if teachModalOpen}
  <TeachKnowledgeModal
    fid={selectedFid > 0 ? selectedFid : null}
    fname={targetForum?.fname ?? activeResult?.fname ?? ''}
    initialSampleText={teachSampleText}
    onclose={() => (teachModalOpen = false)}
    onsaved={() => {
      void runQuick(selectedFid, true);
    }}
  />
{/if}
