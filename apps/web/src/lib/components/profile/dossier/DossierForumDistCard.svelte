<script lang="ts">
  import { uniqueKey } from '$lib/utils/dedupe';
  import type { UserForumFootprint } from '$lib/types';
  import { forumTitle } from '$lib/utils/format';
  import { bawuRole } from '$lib/utils/labels';
  import Badge from '../../ui/Badge.svelte';
  import State from '../../ui/State.svelte';
  import {
    footprintMetric,
    normalizeFname,
    sourceText,
    type ShareSegment,
  } from './dossier-helpers';

  let {
    footprints,
    shareBar,
    hasPostCounts,
    maxBarMetric,
    selectedForum,
    showAllForums = $bindable(false),
    onToggleForum,
  }: {
    footprints: UserForumFootprint[];
    shareBar: ShareSegment[];
    hasPostCounts: boolean;
    maxBarMetric: number;
    selectedForum: string;
    showAllForums: boolean;
    onToggleForum: (fname: string | null) => void;
  } = $props();

  const visibleFootprints = $derived(showAllForums ? footprints : footprints.slice(0, 12));

  /** 列表里的条和上方图例用同一种颜色，没进前五的归到「其他」的灰 */
  const barColor = (fp: UserForumFootprint): string =>
    shareBar.find((seg) => seg.fname === fp.fname)?.color ?? 'var(--line-strong)';
</script>

<!-- 贴吧分布（SVG 占比条 + 横向条形图） -->
<section class="card flex flex-col gap-2 p-3" data-chart="forum-distribution">
  <div class="flex items-center justify-between gap-2">
    <h3 class="text-sm font-medium">贴吧分布</h3>
    <span class="text-xs text-ink-3 tabular-nums">
      {footprints.length ? `共 ${footprints.length} 个吧${hasPostCounts ? '' : '（按等级）'}` : '暂无数据'}
    </span>
  </div>

  {#if !footprints.length}
    <State compact text="暂未发现公开贴吧足迹，可展开下方「定向检测贴吧等级」查询指定贴吧。" />
  {:else}
    {#if shareBar.length > 0}
      <div class="flex flex-col gap-1.5">
        <svg viewBox="0 0 320 10" class="h-2.5 w-full overflow-hidden rounded-full bg-sunken" role="img" aria-label="贴吧活跃占比分布">
          {#each shareBar as seg, __i (uniqueKey(seg.key, __i))}
            {#if seg.fname}
              <g
                role="button"
                tabindex="0"
                aria-label={`${seg.label} ${seg.pct}%`}
                class="cursor-pointer"
                opacity={selectedForum && normalizeFname(selectedForum) !== normalizeFname(seg.fname) ? 0.35 : 1}
                onclick={() => onToggleForum(seg.fname)}
                onkeydown={(e) => {
                  if (e.key === 'Enter' || e.key === ' ') {
                    e.preventDefault();
                    onToggleForum(seg.fname);
                  }
                }}
              >
                <rect x={seg.x} y="0" width={seg.width} height="10" fill={seg.color}>
                  <title>{seg.label}: {seg.value}{hasPostCounts ? ' 条' : ''}（{seg.pct}%）</title>
                </rect>
              </g>
            {:else}
              <g opacity={selectedForum ? 0.35 : 1}>
                <rect x={seg.x} y="0" width={seg.width} height="10" fill={seg.color}>
                  <title>{seg.label}: {seg.value}{hasPostCounts ? ' 条' : ''}（{seg.pct}%）</title>
                </rect>
              </g>
            {/if}
          {/each}
        </svg>
        <div class="flex flex-wrap gap-x-2.5 gap-y-1 text-[11px] text-ink-2">
          {#each shareBar as seg, __i (uniqueKey(seg.key, __i))}
            {#if seg.fname}
              <button
                type="button"
                class="inline-flex items-center gap-1 rounded-sm px-0.5 transition-opacity hover:text-ink pointer-coarse:min-h-9 {selectedForum && normalizeFname(selectedForum) !== normalizeFname(seg.fname) ? 'opacity-45' : ''}"
                onclick={() => onToggleForum(seg.fname)}
              >
                <span class="size-2 shrink-0 rounded-full" style:background={seg.color}></span>
                <span class="max-w-24 truncate">{seg.label}</span>
                <span class="text-ink-3 tabular-nums">{seg.pct}%</span>
              </button>
            {:else}
              <span class="inline-flex items-center gap-1">
                <span class="size-2 shrink-0 rounded-full" style:background={seg.color}></span>
                <span>{seg.label}</span>
                <span class="text-ink-3 tabular-nums">{seg.pct}%</span>
              </span>
            {/if}
          {/each}
        </div>
      </div>
    {/if}

    <ul class="flex flex-col gap-1">
      {#each visibleFootprints as fp, __i (uniqueKey(`${fp.fid}-${fp.fname}`, __i))}
        {const active = $derived(normalizeFname(selectedForum) === normalizeFname(fp.fname))}
        {const ratio = $derived(Math.max(0.03, Math.min(1, footprintMetric(fp, hasPostCounts) / maxBarMetric)))}
        {const sources = $derived(sourceText(fp.sources))}
        <li>
          <button
            type="button"
            aria-pressed={active}
            class="flex w-full flex-col gap-1.5 rounded-lg border px-2 py-1.5 text-left transition-colors {active
              ? 'border-accent bg-accent-soft/60'
              : 'border-transparent hover:bg-hover'}"
            onclick={() => onToggleForum(fp.fname)}
          >
            <div class="flex items-center gap-1.5 text-xs">
              <span class="min-w-16 flex-1 truncate font-medium text-ink">{forumTitle(fp.fname)}</span>
              {#if fp.bawu_role !== 'none'}
                <Badge tone="info">{bawuRole[fp.bawu_role]}</Badge>
              {/if}
              {#if sources}<span class="min-w-0 shrink truncate text-[11px] text-ink-3">{sources}{fp.sign_days ? ` · 签到 ${fp.sign_days} 天` : ''}</span>{/if}
              <span
                class="w-10 shrink-0 text-right text-[11px] font-medium tabular-nums {fp.level > 0 ? 'text-ink-2' : 'text-ink-3'}"
                title={fp.level > 0 ? '本吧等级' : '还没有查到等级'}>{fp.level > 0 ? `Lv.${fp.level}` : 'Lv.–'}</span
              >
              <span class="w-10 shrink-0 text-right text-[11px] text-ink-3 tabular-nums">
                {#if fp.post_count > 0}
                  {fp.post_count} 条
                {:else if fp.is_follow === true}
                  已关注
                {:else if fp.is_follow === false}
                  未关注
                {:else}
                  无发言
                {/if}
              </span>
            </div>
            <svg viewBox="0 0 240 6" class="h-1.5 w-full overflow-hidden rounded-full bg-sunken" aria-hidden="true">
              <rect
                x="0"
                y="0"
                width={footprintMetric(fp, hasPostCounts) > 0 ? ratio * 240 : 0}
                height="6"
                rx="3"
                fill={barColor(fp)}
              />
            </svg>
          </button>
        </li>
      {/each}
    </ul>

    {#if footprints.length > 12}
      <button
        type="button"
        class="btn btn-quiet w-full"
        onclick={() => (showAllForums = !showAllForums)}
      >
        {showAllForums ? '收起部分贴吧' : `展开全部 ${footprints.length} 个贴吧`}
      </button>
    {/if}
  {/if}
</section>
