<script lang="ts">
  import Select from '$lib/components/ui/Select.svelte';
  import ChevronDown from 'lucide-svelte/icons/chevron-down';
  import Radar from 'lucide-svelte/icons/radar';
  import Search from 'lucide-svelte/icons/search';
  import X from 'lucide-svelte/icons/x';
  import { dedupeBy, uniqueKey } from '$lib/utils/dedupe';
  import type { ContentSnapshot, UserDossier } from '$lib/types';
  import { forumTitle, timeAgo } from '$lib/utils/format';
  import { savePref } from '$lib/utils/storage';
  import ImageGrid from '../../browse/ImageGrid.svelte';
  import Badge from '../../ui/Badge.svelte';
  import State from '../../ui/State.svelte';
  import { normalizeFname, SNAPSHOT_SOURCE_LABELS } from './dossier-helpers';

  let {
    dossier,
    probeOpen = $bindable(false),
    probeInput = $bindable(''),
    probing,
    boundCount,
    selectedForum = $bindable(''),
    keywordFilter = $bindable(''),
    isHidePosts,
    searchFallbackCount,
    onProbeBound,
    onProbeCustom,
    onopenSnapshot,
  }: {
    dossier: UserDossier;
    probeOpen: boolean;
    probeInput: string;
    probing: boolean;
    boundCount: number;
    selectedForum: string;
    keywordFilter: string;
    isHidePosts: boolean;
    searchFallbackCount: number;
    onProbeBound: () => void;
    onProbeCustom: () => void;
    onopenSnapshot: (item: ContentSnapshot) => void;
  } = $props();

  const timeline = $derived(dossier.timeline ?? []);
  const timelineForums = $derived([...new Set(timeline.map((item) => item.fname).filter(Boolean))]);
  const filteredTimeline = $derived.by(() => {
    const forumNeedle = normalizeFname(selectedForum);
    const kw = keywordFilter.trim().toLowerCase();
    return dedupeBy(timeline, (item) => item.id).filter((item) => {
      if (forumNeedle && normalizeFname(item.fname) !== forumNeedle) return false;
      if (kw) {
        const haystack = `${item.title}\n${item.content}\n${item.fname}`.toLowerCase();
        if (!haystack.includes(kw)) return false;
      }
      return true;
    });
  });

  function toggleKeyword(word: string) {
    keywordFilter = keywordFilter.trim().toLowerCase() === word.toLowerCase() ? '' : word;
  }

  function clearFilters() {
    selectedForum = '';
    keywordFilter = '';
  }
</script>

<!-- 定向检测贴吧等级 -->
<section class="card overflow-hidden">
  <button
    type="button"
    class="flex w-full items-center gap-2 px-3 py-2.5 text-left text-sm hover:bg-hover"
    aria-expanded={probeOpen}
    onclick={() => {
      probeOpen = !probeOpen;
      savePref('dossier.probe', probeOpen);
    }}
  >
    <Radar size={15} class="shrink-0 text-accent-text" />
    <span class="font-medium">定向检测贴吧等级</span>
    {#if dossier.privacy.like_visibility !== 'public'}
      <span class="ml-auto truncate text-xs text-ink-3">隐藏关注也能查</span>
    {:else}
      <span class="ml-auto text-xs text-ink-3">补充检测</span>
    {/if}
    <ChevronDown size={14} class="shrink-0 text-ink-3 transition-transform {probeOpen ? 'rotate-180' : ''}" />
  </button>
  {#if probeOpen}
    <div class="flex flex-col gap-2.5 border-t border-line p-3">
      <button
        type="button"
        class="btn w-full"
        disabled={probing || boundCount === 0}
        onclick={onProbeBound}
      >
        <Radar size={13} />
        {#if probing}正在检测…{:else}检测全部已绑定贴吧（{boundCount}）{/if}
      </button>
      <form
        class="flex items-center gap-1.5"
        onsubmit={(e) => {
          e.preventDefault();
          onProbeCustom();
        }}
      >
        <input
          class="field flex-1"
          bind:value={probeInput}
          placeholder="输入贴吧名，多个用逗号或空格分隔"
          aria-label="输入要检测的贴吧名"
          disabled={probing}
        />
        <button
          type="submit"
          class="btn btn-primary"
          disabled={probing || !probeInput.trim()}
        >
          检测
        </button>
      </form>
    </div>
  {/if}
</section>

<!-- 高频关键词 -->
<section class="flex flex-col gap-2">
  <h3 class="px-0.5 text-sm font-medium">常用词</h3>
  {#if dossier.top_keywords.length > 0}
    <div class="flex flex-wrap gap-1.5">
      {#each dossier.top_keywords as kw, __i (uniqueKey(kw.word, __i))}
        {const pressed = $derived(keywordFilter.trim().toLowerCase() === kw.word.toLowerCase())}
        <button
          type="button"
          aria-pressed={pressed}
          class="chip h-6 px-2.5 text-xs pointer-coarse:h-9"
          onclick={() => toggleKeyword(kw.word)}
        >
          <span>{kw.word}</span>
          <span class="text-[11px] opacity-65 tabular-nums">{kw.count}</span>
        </button>
      {/each}
    </div>
  {:else}
    <p class="px-0.5 text-xs text-ink-3">发言较少，暂无明显高频词</p>
  {/if}
</section>

<!-- 可筛选时间轴 -->
<section class="flex flex-col gap-2 pt-1">
  <div class="flex items-center justify-between gap-2 px-0.5">
    <h3 class="text-sm font-medium">足迹时间轴</h3>
    <span class="text-xs text-ink-3 tabular-nums">
      {filteredTimeline.length}{filteredTimeline.length !== timeline.length ? ` / ${timeline.length}` : ''} 条
    </span>
  </div>

  <div class="flex items-center gap-1.5">
    <div class="relative min-w-0 flex-1">
      <Search size={13} class="pointer-events-none absolute top-1/2 left-2.5 -translate-y-1/2 text-ink-3" />
      <input
        class="field pl-7"
        bind:value={keywordFilter}
        placeholder="按关键词筛选时间轴…"
        aria-label="按关键词筛选时间轴"
      />
    </div>
    {#if timelineForums.length > 1}
      <Select
        class="w-auto min-w-28 max-w-36"
        bind:value={selectedForum}
        ariaLabel="按贴吧筛选时间轴"
        title="按贴吧筛选时间轴"
        options={[{ value: '', label: '全部贴吧' }, ...timelineForums.map((fname) => ({ value: fname, label: forumTitle(fname) }))]}
      />
    {/if}
  </div>

  {#if selectedForum || keywordFilter.trim()}
    <div class="flex flex-wrap items-center gap-1.5 text-xs">
      {#if selectedForum}
        <button
          type="button"
          class="inline-flex items-center gap-1 rounded-full bg-accent-soft px-2 py-0.5 text-accent-text pointer-coarse:min-h-9 pointer-coarse:px-3"
          onclick={() => (selectedForum = '')}
        >
          <span>{forumTitle(selectedForum)}</span>
          <X size={11} />
        </button>
      {/if}
      {#if keywordFilter.trim()}
        <button
          type="button"
          class="inline-flex items-center gap-1 rounded-full bg-accent-soft px-2 py-0.5 text-accent-text pointer-coarse:min-h-9 pointer-coarse:px-3"
          onclick={() => (keywordFilter = '')}
        >
          <span>词：{keywordFilter.trim()}</span>
          <X size={11} />
        </button>
      {/if}
      <button type="button" class="link ml-1 text-xs" onclick={clearFilters}>清除筛选</button>
    </div>
  {/if}

  <ul>
    {#each filteredTimeline as item, __i (uniqueKey(item.id, __i))}
      {const srcBadge = $derived(SNAPSHOT_SOURCE_LABELS[item.source])}
      <li class="relative border-b border-line py-3 last:border-0">
        <button
          type="button"
          class="block w-full text-left after:absolute after:inset-0 hover:text-accent-text"
          onclick={() => onopenSnapshot(item)}
        >
          <span class="line-clamp-1 text-sm font-medium">{item.title || '（无标题）'}</span>
        </button>
        {#if item.content}
          <p class="read mt-0.5 line-clamp-3 text-sm text-ink-2">{item.content}</p>
        {/if}
        {#if item.images.length}
          <ImageGrid
            compact
            images={item.images.map((url) => ({
              thumb_url: url,
              origin_url: url,
              width: null,
              height: null,
            }))}
          />
        {/if}
        <div class="mt-1 flex flex-wrap items-center gap-1.5 text-xs text-ink-3">
          <span>{forumTitle(item.fname)}{item.floor ? ` · ${item.floor} 楼` : ''} · {timeAgo(item.created_at)}</span>
          {#if srcBadge}
            <Badge tone={srcBadge.tone}>{srcBadge.label}</Badge>
          {/if}
        </div>
      </li>
    {:else}
      <li>
        <State
          compact
          text={selectedForum || keywordFilter.trim()
            ? '暂无相关记录'
            : isHidePosts && searchFallbackCount === 0
              ? '对方已隐藏主页动态'
              : '暂无记录'}
        />
      </li>
    {/each}
  </ul>
</section>
