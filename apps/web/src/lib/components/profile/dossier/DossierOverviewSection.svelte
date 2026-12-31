<script lang="ts">
  import { uniqueKey } from '$lib/utils/dedupe';
  import type { UserDossier } from '$lib/types';
  import Badge from '../../ui/Badge.svelte';

  let {
    dossier,
    postVisLabel,
    likeVisLabel,
    usedFallback,
    searchFallbackCount,
    isHidePosts,
    timelineCount,
    uniqueAliases,
  }: {
    dossier: UserDossier;
    postVisLabel: string;
    likeVisLabel: string;
    usedFallback: boolean;
    searchFallbackCount: number;
    isHidePosts: boolean;
    timelineCount: number;
    uniqueAliases: string[];
  } = $props();
</script>

<!-- 隐私状态与曾用名 -->
<section class="flex flex-col gap-2">
  <div class="flex flex-wrap items-center gap-1.5">
    <Badge>{postVisLabel}</Badge>
    <Badge>{likeVisLabel}</Badge>
    {#if dossier.privacy.like_visibility !== 'public' && dossier.privacy.like_forum_count_hint !== null}
      <span class="text-xs text-ink-3 tabular-nums">共关注 {dossier.privacy.like_forum_count_hint} 个吧</span>
    {/if}
    {#if usedFallback && searchFallbackCount === 0}
      <Badge tone="info">已通过公开记录还原</Badge>
    {/if}
  </div>
  {#if searchFallbackCount > 0}
    <div
      class="rounded-lg bg-accent-soft/80 px-2.5 py-1.5 text-xs leading-relaxed text-accent-text"
      data-testid="dossier-search-fallback-notice"
    >
      {#if isHidePosts}
        对方已隐藏主页动态 · 已通过全站公开记录补全 <span class="font-semibold tabular-nums">{searchFallbackCount}</span> 条发言
      {:else}
        已通过全站公开记录补全 <span class="font-semibold tabular-nums">{searchFallbackCount}</span> 条发言
      {/if}
    </div>
  {:else if isHidePosts && timelineCount === 0}
    <div
      class="rounded-lg bg-sunken px-2.5 py-1.5 text-xs leading-relaxed text-ink-2"
      data-testid="dossier-hidden-empty-notice"
    >
      对方已隐藏主页动态，且暂未在公开贴中检索到近期发言
    </div>
  {/if}
  {#if uniqueAliases.length}
    <div class="flex flex-wrap items-center gap-1.5 text-xs">
      <span class="text-ink-3">曾用名</span>
      {#each uniqueAliases as alias, __i (uniqueKey(alias, __i))}
        <span class="rounded-md bg-sunken px-1.5 py-0.5 text-ink-2">{alias}</span>
      {/each}
    </div>
  {/if}
</section>
