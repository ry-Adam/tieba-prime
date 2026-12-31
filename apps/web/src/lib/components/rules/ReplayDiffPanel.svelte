<script lang="ts">
  import AlertCircle from 'lucide-svelte/icons/alert-circle';
  import { uniqueKey } from '$lib/utils/dedupe';
  import ArrowRight from 'lucide-svelte/icons/arrow-right';
  import ChevronDown from 'lucide-svelte/icons/chevron-down';
  import FlaskConical from 'lucide-svelte/icons/flask-conical';
  import LoaderCircle from 'lucide-svelte/icons/loader-circle';
  import ShieldAlert from 'lucide-svelte/icons/shield-alert';
  import { ApiError, api, errorText } from '$lib/api';
  import { data } from '$lib/stores/data.svelte';
  import type { ReplayForumResponse, RulePreset } from '$lib/types';
  import { forumTitle } from '$lib/utils/format';
  import { moderationAction } from '$lib/utils/labels';
  import Badge from '../ui/Badge.svelte';

  let { draft, baseline }: { draft: RulePreset; baseline: RulePreset | null } = $props();

  const availableForums = $derived(draft.scope === 'forum_patrol' ? data.managed : data.forums.value);
  let selectedFid = $state<number | null>(null);
  let runModelForChanged = $state(false);
  let onlyChanged = $state(false);
  let loading = $state(false);
  let result = $state<ReplayForumResponse | null>(null);
  let errorMsg = $state<string | null>(null);
  let cooldownMsg = $state<string | null>(null);
  let expandedKey = $state<string | null>(null);

  const activeForum = $derived(
    availableForums.find((f) => f.fid === selectedFid) ??
      availableForums.find((f) => draft.forum_fids.includes(f.fid)) ??
      availableForums[0] ??
      null,
  );
  const canUseModelReview = $derived(!!activeForum && data.canManage(activeForum.fid));

  const BUCKET_LABEL: Record<string, string> = {
    auto: '自动处置',
    review: '送待审',
    clean: '放行',
  };

  function actionText(action: string | null | undefined, bucket: string | null | undefined): string {
    if (!action && !bucket) return '未记录';
    const mappedAction = action ? (moderationAction as Record<string, string>)[action] : undefined;
    if (mappedAction && action !== 'none') return mappedAction;
    if (bucket && BUCKET_LABEL[bucket]) return BUCKET_LABEL[bucket];
    return action === 'none' || !action ? '不处置' : '需核对';
  }

  function diffBadge(status: string, promptUnverified: boolean): { label: string; tone: 'danger' | 'ok' | 'warn' | 'neutral' } {
    if (promptUnverified || status === 'unverified') return { label: '待复核', tone: 'warn' };
    if (status === 'newly_caught' || status === 'escalated') return { label: '变严', tone: 'danger' };
    if (status === 'newly_released' || status === 'relaxed') return { label: '变宽', tone: 'ok' };
    return { label: '未变', tone: 'neutral' };
  }

  const visibleItems = $derived.by(() => {
    if (!result) return [];
    if (!onlyChanged) return result.items;
    return result.items.filter(
      (item) => item.diff_status !== 'unchanged' || item.prompt_changed_unverified,
    );
  });

  async function runReplay() {
    if (!activeForum) return;
    loading = true;
    errorMsg = null;
    cooldownMsg = null;
    try {
      const resp = await api.replayForum({
        fid: activeForum.fid,
        forum_name: activeForum.fname,
        preset_id: draft.id || null,
        preset_override: $state.snapshot(draft),
        baseline_preset_id: baseline?.id ?? null,
        baseline_preset_override: baseline ? $state.snapshot(baseline) : null,
        limit: 20,
        run_model_for_changed: canUseModelReview ? runModelForChanged : false,
        max_model_calls: 8,
        items: [],
      });
      result = resp;
    } catch (e) {
      result = null;
      if (e instanceof ApiError && e.status === 429) {
        cooldownMsg = errorText(e) || '回放操作太频繁，请稍候片刻再试。';
      } else {
        errorMsg = errorText(e);
      }
    } finally {
      loading = false;
    }
  }
</script>

<section class="mt-6 rounded-xl border border-line bg-bg/50 p-4">
  <div class="flex flex-col gap-3 sm:flex-row sm:flex-wrap sm:items-center sm:justify-between">
    <h4 class="flex shrink-0 items-center gap-1.5 whitespace-nowrap text-sm font-semibold text-ink">
      <FlaskConical size={15} class="shrink-0 text-accent-text" />拿本吧最近 20 帖对比回放
    </h4>
    <div class="flex min-w-0 items-center gap-2 sm:max-w-full sm:flex-[1_1_16rem] sm:justify-end">
      {#if availableForums.length > 1}
        <select
          class="field h-9 min-w-0 flex-1 truncate text-sm sm:max-w-52"
          aria-label="选择回放贴吧"
          value={activeForum?.fid ?? ''}
          onchange={(e) => (selectedFid = Number(e.currentTarget.value))}
        >
          {#each availableForums as f, __i (uniqueKey(f.fid, __i))}
            <option value={f.fid}>{forumTitle(f.fname)}</option>
          {/each}
        </select>
      {/if}

      <button
        type="button"
        class="btn btn-primary h-9 shrink-0 whitespace-nowrap px-4 text-sm"
        data-testid="rules-replay-btn"
        disabled={loading || !activeForum}
        onclick={runReplay}
      >
        {#if loading}
          <LoaderCircle size={13} class="animate-spin" />正在回放…
        {:else}
          开始回放
        {/if}
      </button>
    </div>
  </div>

  {#if canUseModelReview}
    <label class="mt-3 inline-flex cursor-pointer items-center gap-1.5 text-sm text-ink-2">
      <input type="checkbox" bind:checked={runModelForChanged} />
      开启智能复核
    </label>
  {/if}

  {#if cooldownMsg}
    <div
      data-testid="replay-cooldown-notice"
      class="mt-3 flex items-center gap-2 rounded-lg border border-warn-text/20 bg-warn-soft px-3 py-2 text-xs text-warn-text"
      role="status"
    >
      <AlertCircle size={14} class="shrink-0" />
      <span>{cooldownMsg}</span>
    </div>
  {/if}

  {#if errorMsg}
    <div class="mt-3 flex items-center gap-2 rounded-lg border border-danger/20 bg-danger-soft px-3 py-2 text-xs text-danger-text" role="alert">
      <AlertCircle size={14} class="shrink-0" />
      <span>{errorMsg}</span>
    </div>
  {/if}

  {#if result}
    {const s = $derived(result.summary)}
    {const stricter = $derived(s.newly_caught + s.escalated)}
    {const looser = $derived(s.newly_released + s.relaxed)}
    <div class="mt-4 space-y-3">
      <!-- Summary bar -->
      <div
        data-testid="replay-summary"
        class="flex flex-wrap items-center gap-x-4 gap-y-2 rounded-lg border border-line bg-panel px-3.5 py-2.5 text-xs tabular-nums"
      >
        <span class="font-medium text-ink">样本 {s.total_items} 条</span>
        <span class="text-danger-text">变严 {stricter}</span>
        <span class="text-ok-text">变宽 {looser}</span>
        <span class="text-ink-3">未变 {s.unchanged}</span>
        {#if s.unverified > 0 || s.prompt_changed_unverified > 0}
          <span class="font-medium text-warn-text">
            待复核 / 未验证 {Math.max(s.unverified, s.prompt_changed_unverified)}
          </span>
        {/if}
        <button
          type="button"
          class="chip ml-auto"
          data-testid="replay-filter-changed"
          aria-pressed={onlyChanged}
          onclick={() => (onlyChanged = !onlyChanged)}
        >
          {onlyChanged ? '仅看变化' : '全部'}
        </button>
      </div>

      <!-- Diff list -->
      <ul data-testid="replay-diff-list" class="divide-y divide-line overflow-hidden rounded-lg border border-line bg-panel">
        {#each visibleItems as item, __i (uniqueKey(`${item.tid}-${item.pid ?? 0}`, __i))}
          {const key = $derived(`${item.tid}-${item.pid ?? 0}`)}
          {const badge = $derived(diffBadge(String(item.diff_status), item.prompt_changed_unverified))}
          {const isOpen = $derived(expandedKey === key)}
          <li data-testid="replay-diff-item" class="px-3.5 py-2.5 text-xs">
            <button
              type="button"
              class="flex w-full items-start gap-2.5 text-left"
              aria-expanded={isOpen}
              onclick={() => (expandedKey = isOpen ? null : key)}
            >
              <div class="min-w-0 flex-1">
                <div class="flex flex-wrap items-center gap-1.5">
                  <span class="truncate font-medium text-ink">{item.thread_title || '（无标题）'}</span>
                  <Badge tone={badge.tone}>{badge.label}</Badge>
                  {#if item.verification_note?.includes('保护')}
                    <span class="inline-flex items-center gap-1 rounded bg-accent-soft px-1.5 py-0.5 text-[11px] text-accent-text">
                      <ShieldAlert size={11} />受保护 · 跳过处置
                    </span>
                  {/if}
                </div>
                {#if item.content_preview}
                  <p class="mt-0.5 line-clamp-1 text-ink-3">{item.content_preview}</p>
                {/if}
                <div class="mt-1.5 flex flex-wrap items-center gap-1.5 text-[11px] text-ink-2">
                  <span class="rounded bg-sunken px-1.5 py-0.5">调整前：{actionText(item.baseline_action, item.baseline_bucket)}</span>
                  <ArrowRight size={11} class="text-ink-3" />
                  <span class="rounded bg-accent-soft px-1.5 py-0.5 font-medium text-accent-text">
                    调整后：{actionText(item.candidate_action, item.candidate_bucket)}
                  </span>
                </div>
              </div>
              <ChevronDown size={14} class="mt-0.5 shrink-0 text-ink-3 transition-transform {isOpen ? 'rotate-180' : ''}" />
            </button>
            {#if isOpen}
              <div class="mt-2 rounded-lg bg-bg p-2.5 text-[11px] leading-relaxed text-ink-2">
                {#if item.cleaned_preview}
                  <p><span class="text-ink-3">清洗后文本：</span>{item.cleaned_preview}</p>
                {/if}
                {#if item.matched_lore_titles.length}
                  <p class="mt-1"><span class="text-ink-3">命中词库：</span>{item.matched_lore_titles.join('、')}</p>
                {/if}
                {#if item.candidate_reason}
                  <p class="mt-1"><span class="text-ink-3">判定说明：</span>{item.candidate_reason}</p>
                {/if}
                {#if item.verification_note}
                  <p class="mt-1 text-warn-text">{item.verification_note}</p>
                {/if}
              </div>
            {/if}
          </li>
        {:else}
          <li class="px-4 py-6 text-center text-xs text-ink-3">
            {onlyChanged ? '当前样本中没有发生变化的条目' : '没有获取到可回放的近期帖子'}
          </li>
        {/each}
      </ul>
    </div>
  {/if}
</section>
