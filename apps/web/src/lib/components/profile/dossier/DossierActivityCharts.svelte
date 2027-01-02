<script lang="ts">
  import { uniqueKey } from '$lib/utils/dedupe';
  import { heatColor, pad2, type CalendarData, type HourlyData } from './dossier-helpers';

  let {
    calendar,
    hourly,
    range,
    hasEarlier,
    recentTotal,
    onRangeChange,
  }: {
    calendar: CalendarData;
    hourly: HourlyData;
    range: 'recent' | 'earlier';
    hasEarlier: boolean;
    recentTotal: number;
    onRangeChange: (value: 'recent' | 'earlier') => void;
  } = $props();
</script>

<!-- 近 12 周活跃热力图（UTC+8 84 天） -->
<section class="card flex flex-col gap-2 p-3">
  <div class="flex min-h-6 items-center justify-between gap-2">
    <h3 class="text-sm font-medium">{range === 'recent' ? '近 12 周活跃' : '更早的活跃'}</h3>
    {#if hasEarlier}
      <div class="flex rounded-md bg-sunken p-0.5 text-xs" role="group" aria-label="活跃时段">
        {#each [['recent', '近 12 周'], ['earlier', '更早']] as const as [value, label] (value)}
          <button
            type="button"
            class="rounded-sm px-2 leading-5 pointer-coarse:min-h-9 {range === value ? 'bg-raised font-medium text-accent-text shadow-sm' : 'text-ink-3 hover:text-ink'}"
            aria-pressed={range === value}
            onclick={() => onRangeChange(value)}>{label}</button
          >
        {/each}
      </div>
    {/if}
  </div>
  <p class="text-xs text-ink-3 tabular-nums">
    {calendar.from.replaceAll('-', '.')} – {calendar.to.replaceAll('-', '.')} · {calendar.total
      ? `共 ${calendar.total} 条`
      : hasEarlier
        ? '这段时间没有发言'
        : '暂无发言记录'}{range === 'earlier' && recentTotal === 0 ? '，近 12 周没有发言' : ''}
  </p>
  <svg viewBox="0 0 274 118" class="w-full" role="img" aria-label="近 12 周每日发言热力图">
    <desc>{calendar.from} 到 {calendar.to}，共 {calendar.total} 条发言</desc>
    {#each calendar.monthTicks as tick, __i (uniqueKey(tick.col, __i))}
      <text x={22 + tick.col * 21} y="10" font-size="9" fill="var(--ink-3)">{tick.label}</text>
    {/each}
    {#each [[0, '一'], [2, '三'], [4, '五'], [6, '日']] as const as [r, label] (r)}
      <text x="4" y={17 + r * 14.4 + 9} font-size="9" fill="var(--ink-3)">{label}</text>
    {/each}
    {#each calendar.cells as cell, __i (uniqueKey(cell.date, __i))}
      {#if !cell.isFuture}
        <rect
          x={22 + cell.col * 21}
          y={17 + cell.row * 14.4}
          width="18"
          height="11.6"
          rx="2.5"
          fill={heatColor(cell.level)}
          stroke={cell.level === 0 ? 'var(--line)' : 'transparent'}
          stroke-width="0.75"
        >
          <title>{cell.date}：{cell.count} 条</title>
        </rect>
      {/if}
    {/each}
  </svg>
  <div class="flex items-center justify-between text-[11px] text-ink-3">
    <span>{calendar.peakDate ? `最活跃 ${calendar.peakDate.replaceAll('-', '.')}，${calendar.maxCount} 条` : ''}</span>
    <span class="inline-flex items-center gap-1">
      少
      {#each [0, 1, 2, 3, 4] as lvl (lvl)}
        <span
          class="inline-block size-2.5 rounded-[2px] border border-line/60"
          style:background={heatColor(lvl as 0 | 1 | 2 | 3 | 4)}
        ></span>
      {/each}
      多
    </span>
  </div>
</section>

<!-- 24 小时作息分布 -->
<section class="card flex flex-col gap-2 p-3">
  <div class="flex items-baseline justify-between gap-2">
    <h3 class="text-sm font-medium">24 小时作息</h3>
    <span class="text-xs text-ink-3 tabular-nums">
      {#if hourly.peak}
        高峰 {pad2(hourly.peak.hour)}:00（{hourly.peak.count} 条）
      {:else}
        暂无数据
      {/if}
    </span>
  </div>
  <svg viewBox="0 0 312 68" class="w-full" role="img" aria-label="24 小时活跃分布柱状图">
    <line x1="0" y1="52" x2="312" y2="52" stroke="var(--line)" stroke-width="1" />
    {#each hourly.bins as bin, __i (uniqueKey(bin.hour, __i))}
      {const barH = $derived(hourly.maxCount > 0 && bin.count > 0 ? Math.max(4, (bin.count / hourly.maxCount) * 46) : 2)}
      {const isPeak = $derived(hourly.peak?.hour === bin.hour && bin.count > 0)}
      <rect
        x={bin.hour * 13 + 1.5}
        y={52 - barH}
        width="10"
        height={barH}
        rx="2"
        fill={bin.count === 0
          ? 'var(--line)'
          : isPeak
            ? 'var(--accent)'
            : 'color-mix(in srgb, var(--accent) 60%, var(--sunken))'}
      >
        <title>{pad2(bin.hour)}:00–{pad2(bin.hour)}:59: {bin.count} 条</title>
      </rect>
    {/each}
    {#each [0, 6, 12, 18, 23] as mark, __i (uniqueKey(mark, __i))}
      <text
        x={mark * 13 + 6.5}
        y="64"
        font-size="9"
        text-anchor={mark === 0 ? 'start' : mark === 23 ? 'end' : 'middle'}
        fill="var(--ink-3)"
      >{pad2(mark)}</text>
    {/each}
  </svg>
</section>
