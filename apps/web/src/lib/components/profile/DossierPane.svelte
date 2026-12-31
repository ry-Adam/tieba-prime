<script module lang="ts">
  import type { JsonValue } from '$lib/types';

  const cachedDossierMaterials = new Map<string, Record<string, JsonValue>>();

  export function readCachedDossierMaterial(portrait: string): Record<string, JsonValue> | null {
    return cachedDossierMaterials.get(portrait) ?? null;
  }
</script>

<script lang="ts">
  import { untrack } from 'svelte';
  import AlertTriangle from 'lucide-svelte/icons/alert-triangle';
  import BarChart3 from 'lucide-svelte/icons/bar-chart-3';
  import { api, errorText } from '$lib/api';
  import { data } from '$lib/stores/data.svelte';
  import { swrCache } from '$lib/stores/swr-cache';
  import { ui } from '$lib/stores/ui.svelte';
  import type { ContentSnapshot, UserCard, UserDossier } from '$lib/types';
  import { dedupeBy } from '$lib/utils/dedupe';
  import { displayName, toDate } from '$lib/utils/format';
  import { likeVisibility, postVisibility } from '$lib/utils/labels';
  import { loadPref } from '$lib/utils/storage';
  import State from '../ui/State.svelte';
  import DossierActivityCharts from './dossier/DossierActivityCharts.svelte';
  import DossierForumDistCard from './dossier/DossierForumDistCard.svelte';
  import DossierFootprintSection from './dossier/DossierFootprintSection.svelte';
  import DossierOverviewSection from './dossier/DossierOverviewSection.svelte';
  import {
    buildAssistantDossierMaterial,
    buildDossierMaterial,
    buildShareBar,
    computeCalendar,
    computeDailyCounts,
    computeHourly,
    localDayKey,
    mergeFootprints,
    normalizeFname,
    startOfDay,
    windowStart,
  } from './dossier/dossier-helpers';

  let {
    portrait,
    card,
    onopenSnapshot,
    onAskAssistant,
  }: {
    portrait: string;
    card: UserCard;
    onopenSnapshot: (item: ContentSnapshot) => void;
    onAskAssistant?: (customQuestion?: string) => void;
  } = $props();

  let dossier = $state<UserDossier | null>(null);
  let error = $state<string | null>(null);
  let loading = $state(false);
  let seq = 0;

  let probeOpen = $state(loadPref('dossier.probe', false));
  let probeInput = $state('');
  let probing = $state(false);
  let probeDegraded = $state<{ failedForums: string[]; notes: string[] } | null>(null);

  let selectedForum = $state('');
  let keywordFilter = $state('');
  let showAllForums = $state(false);
  let rangeChoice = $state<'recent' | 'earlier' | null>(null);

  async function load() {
    const mine = ++seq;
    loading = true;
    error = null;
    const memo = `dossier:${portrait}`;
    const cached = swrCache.isFreshMemo(memo) ? swrCache.peek<UserDossier>(memo) : null;
    if (cached) {
      dossier = cached;
      loading = false;
      return;
    }
    try {
      const result = await api.getUserDossier(portrait);
      if (mine !== seq) return;
      dossier = result;
      swrCache.stash(memo, result);
    } catch (e) {
      if (mine === seq) error = errorText(e);
    } finally {
      if (mine === seq) loading = false;
    }
  }

  $effect(() => {
    void portrait;
    untrack(() => {
      dossier = null;
      error = null;
      selectedForum = '';
      keywordFilter = '';
      rangeChoice = null;
      showAllForums = false;
      probeInput = '';
      probeDegraded = null;
      void load();
    });
  });

  async function runProbe(forumNames: string[], fids: number[]) {
    if (probing || !dossier) return;
    if (!forumNames.length && !fids.length) {
      ui.toast('请输入贴吧名，或先绑定要检测的贴吧', 'info');
      return;
    }
    const mine = seq;
    probing = true;
    try {
      const res = await api.probeUserForums(portrait, {
        forum_names: forumNames,
        fids,
      });
      if (mine !== seq || !dossier) return;
      const failedForums = res.failed_forums ?? [];
      const notes = res.degraded_notes ?? [];
      if (failedForums.length > 0 || notes.length > 0) {
        probeDegraded = { failedForums, notes };
      } else {
        probeDegraded = null;
      }
      if (res.footprints.length > 0) {
        dossier.forum_footprints = mergeFootprints(dossier.forum_footprints, res.footprints);
        if (failedForums.length > 0 || notes.length > 0) {
          ui.toast(
            `已更新 ${res.footprints.length} 个贴吧；${failedForums.length || notes.length} 项探测失败，请勿视为未关注或零等级`,
            'info',
          );
        } else {
          ui.toast(`已更新 ${res.footprints.length} 个贴吧的等级信息`, 'success');
        }
      } else if (failedForums.length > 0 || notes.length > 0) {
        ui.toast('部分贴吧探测失败，请勿将空结果视为未关注或零等级', 'info');
      } else {
        ui.toast('未发现新的贴吧足迹', 'info');
      }
      if (forumNames.length) probeInput = '';
    } catch (e) {
      if (mine === seq) ui.toast(errorText(e), 'danger');
    } finally {
      if (mine === seq) probing = false;
    }
  }

  function probeBoundForums() {
    const fids = data.forums.value.map((f) => f.fid);
    void runProbe([], fids);
  }

  function probeCustomForums() {
    const names = [
      ...new Set(
        probeInput
          .split(/[\s,，、;；\n]+/)
          .map((s) => s.trim().replace(/吧$/, ''))
          .filter(Boolean),
      ),
    ];
    if (!names.length) return;
    void runProbe(names, []);
  }

  const boundCount = $derived(data.forums.value.length);

  const uniqueAliases = $derived.by(() => {
    if (!dossier) return [];
    const currentName = displayName(card).trim();
    return [...new Set(dossier.aliases.map((a) => a.trim()).filter((a) => a && a !== currentName))];
  });

  const postVis = $derived(
    dossier
      ? (postVisibility[dossier.privacy.post_visibility] ?? postVisibility.unknown)
      : postVisibility.unknown,
  );
  const likeVis = $derived(
    dossier
      ? (likeVisibility[dossier.privacy.like_visibility] ?? likeVisibility.unknown)
      : likeVisibility.unknown,
  );
  const degradedWarnings = $derived.by(() => {
    const out: string[] = [];
    for (const note of dossier?.degraded_notes ?? []) {
      if (note?.trim()) out.push(note.trim());
    }
    if (probeDegraded) {
      if (probeDegraded.failedForums.length > 0) {
        out.push(`探测失败贴吧：${probeDegraded.failedForums.join('、')}`);
      }
      for (const note of probeDegraded.notes) {
        if (note?.trim() && !out.includes(note.trim())) out.push(note.trim());
      }
    }
    return out;
  });

  const usedFallback = $derived(
    !!dossier && (dossier.privacy.used_legacy_fallback || dossier.privacy.used_search_fallback),
  );
  const searchFallbackCount = $derived(dossier?.privacy.search_fallback_count ?? 0);
  const isHidePosts = $derived(
    dossier?.privacy.post_visibility === 'hidden' ||
      dossier?.privacy.post_visibility === 'friends_only',
  );

  const footprints = $derived.by(() => {
    const raw = dedupeBy(dossier?.forum_footprints ?? [], (f) => `${f.fid}:${f.fname}`);
    const byPost = raw.some((f) => f.post_count > 0);
    return [...raw].sort((a, b) => {
      const av = byPost ? a.post_count : Math.max(a.level, a.is_follow ? 1 : 0);
      const bv = byPost ? b.post_count : Math.max(b.level, b.is_follow ? 1 : 0);
      if (bv !== av) return bv - av;
      const byName = a.fname.localeCompare(b.fname, 'zh-CN');
      if (byName !== 0) return byName;
      return a.fid - b.fid;
    });
  });
  const hasPostCounts = $derived(footprints.some((f) => f.post_count > 0));
  const maxBarMetric = $derived(
    Math.max(
      1,
      ...footprints.map((f) => (hasPostCounts ? f.post_count : Math.max(f.level, f.is_follow ? 1 : 0))),
    ),
  );
  const shareBar = $derived(buildShareBar(footprints, hasPostCounts));

  function toggleForum(fname: string | null) {
    if (!fname) return;
    selectedForum = normalizeFname(selectedForum) === normalizeFname(fname) ? '' : fname;
  }

  const spokenAt = $derived(
    (dossier?.timeline ?? []).map((item) => toDate(item.created_at)).filter((d): d is Date => d !== null),
  );
  const recentStart = localDayKey(windowStart(startOfDay(new Date())));
  const dailyCounts = $derived(computeDailyCounts(spokenAt, dossier?.daily_activity, recentStart));
  const lastEarlier = $derived.by(() => {
    const day = [...dailyCounts.keys()].filter((d) => d < recentStart).sort().at(-1);
    return day ? new Date(`${day}T00:00:00`) : null;
  });
  const recentTotal = $derived(
    [...dailyCounts].reduce((n, [day, count]) => (day >= recentStart ? n + count : n), 0),
  );
  const range = $derived<'recent' | 'earlier'>(
    lastEarlier ? (rangeChoice ?? (recentTotal > 0 ? 'recent' : 'earlier')) : 'recent',
  );
  const calendar = $derived(
    computeCalendar(dailyCounts, range === 'earlier' && lastEarlier ? lastEarlier : startOfDay(new Date())),
  );
  const hourly = $derived(computeHourly(spokenAt, dossier?.hourly_activity));

  function makeMaterial(): Record<string, JsonValue> {
    return buildDossierMaterial({
      portrait,
      card,
      dossier,
      postVisLabel: postVis.label,
      likeVisLabel: likeVis.label,
      uniqueAliases,
      footprints,
      calendar,
      hourly,
    });
  }

  $effect(() => {
    if (!portrait) return;
    if (dossier || card) {
      cachedDossierMaterials.set(portrait, makeMaterial());
      if (cachedDossierMaterials.size > 32) {
        const oldest = cachedDossierMaterials.keys().next().value;
        if (oldest) cachedDossierMaterials.delete(oldest);
      }
    }
  });

  /** 提问固定不变或使用快捷指令，档案与近期发言作为隔离资料单独附上 */
  export function askAssistant(customQuestion?: string) {
    if (onAskAssistant) {
      onAskAssistant(customQuestion);
      return;
    }
    const question =
      customQuestion?.trim() ||
      '这是单纯用户分析（客观画像），非吧务处置请求。请根据附带的用户档案、IP 属地、常逛贴吧分布与带 UTC+8 标注的近期发言摘录，客观梳理常逛圈层、结合 IP 属地的活跃作息、发言风格、异常信号初筛及代表性原话依据（贴吧站内分享链接不算外链）；不要推测资料里没有的事，不要讨论封禁、拉黑、循环封禁或白名单等处置建议。';
    ui.askAssistant(question, buildAssistantDossierMaterial(makeMaterial()));
  }
</script>

{#if error}
  <State icon={BarChart3} title="足迹加载失败" text={error} retry={load} compact />
{:else if loading || !dossier}
  <State loading compact />
{:else}
  <div class="flex flex-col gap-3">
    {#if degradedWarnings.length > 0}
      <div
        class="flex items-start gap-2 rounded-lg border border-warn/35 bg-warn-soft/50 px-3 py-2 text-xs leading-relaxed text-warn-text"
        role="status"
        data-testid="dossier-degraded-warning"
      >
        <AlertTriangle size={14} class="mt-0.5 shrink-0" />
        <div class="min-w-0 flex-1 space-y-0.5">
          <p class="font-medium">部分数据未能成功获取，请勿将空结果视为零活跃或未关注</p>
          <p class="text-[11px] opacity-90">{degradedWarnings.join('；')}</p>
        </div>
      </div>
    {/if}

    <DossierOverviewSection
      {dossier}
      postVisLabel={postVis.label}
      likeVisLabel={likeVis.label}
      {usedFallback}
      {searchFallbackCount}
      {isHidePosts}
      timelineCount={dossier.timeline?.length ?? 0}
      {uniqueAliases}
    />

    <DossierForumDistCard
      {footprints}
      {shareBar}
      {hasPostCounts}
      {maxBarMetric}
      {selectedForum}
      bind:showAllForums
      onToggleForum={toggleForum}
    />

    <DossierActivityCharts
      {calendar}
      {hourly}
      {range}
      hasEarlier={Boolean(lastEarlier)}
      {recentTotal}
      onRangeChange={(v) => (rangeChoice = v)}
    />

    <DossierFootprintSection
      {dossier}
      bind:probeOpen
      bind:probeInput
      {probing}
      {boundCount}
      bind:selectedForum
      bind:keywordFilter
      {isHidePosts}
      {searchFallbackCount}
      onProbeBound={probeBoundForums}
      onProbeCustom={probeCustomForums}
      {onopenSnapshot}
    />
  </div>
{/if}
