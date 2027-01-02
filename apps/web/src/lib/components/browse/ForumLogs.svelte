<script lang="ts">
  import Select from '$lib/components/ui/Select.svelte';
  import { untrack } from 'svelte';
  import ScrollText from 'lucide-svelte/icons/scroll-text';
  import { api } from '$lib/api';
  import { data } from '$lib/stores/data.svelte';
  import { PagedList } from '$lib/stores/paged.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import { workspace } from '$lib/stores/workspace.svelte';
  import type { BawuLogItem } from '$lib/types';
  import { fullTimeBeijing } from '$lib/utils/format';
  import Badge from '../ui/Badge.svelte';
  import Segmented from '../ui/Segmented.svelte';
  import State from '../ui/State.svelte';
  import MoreRows from './MoreRows.svelte';

  let { fid, reload }: { fid: number; reload: number } = $props();
  let kind = $state<'post' | 'user'>('post');
  let keyword = $state('');
  let actionFilter = $state('');
  const list = new PagedList<BawuLogItem>((page) => api.bawuLogs(fid, kind, page), (row) => row.id, () => `logs:${fid}:${kind}`);

  let shown = '';
  $effect(() => {
    void [fid, reload, kind];
    untrack(() => {
      if (shown !== `${fid}:${kind}`) {
        list.reset();
        list.restore();
        actionFilter = '';
      }
      shown = `${fid}:${kind}`;
      void list.reload();
    });
  });

  const actionTypes = $derived([...new Set(list.rows.map((r) => r.action).filter(Boolean))]);
  const filteredRows = $derived.by(() => {
    const q = keyword.trim().toLowerCase();
    return list.rows.filter((row) => {
      if (actionFilter && row.action !== actionFilter) return false;
      if (!q) return true;
      return `${row.operator} ${row.action} ${row.target} ${row.detail}`.toLowerCase().includes(q);
    });
  });

  const isPortrait = (raw: string) => /^tb\./i.test(raw.trim());
  const isNumeric = (raw: string) => /^\d+$/.test(raw.trim());

  interface TargetView {
    portrait: string | null;
    name: string;
    fallback: string;
    raw: string;
  }

  function targetOf(row: BawuLogItem): TargetView {
    const raw = row.target.trim();
    if (isPortrait(raw)) {
      const seed = data.getUserSeed(raw);
      const named = seed ? (seed.nick_name || seed.user_name || '').trim() : '';
      return { portrait: raw, name: named, fallback: raw, raw };
    }
    if (isNumeric(raw)) {
      return {
        portrait: null,
        name: row.log_type === 'user' ? `用户 ${raw}` : `帖子 ${raw}`,
        fallback: '',
        raw,
      };
    }
    return { portrait: null, name: raw || '未知对象', fallback: '', raw };
  }

  function actionTone(action: string): 'danger' | 'success' | 'info' | 'warn' | 'neutral' {
    if (/删|封禁|驳回|屏蔽|拉黑/.test(action)) return 'danger';
    if (/恢复|解封|通过|解除/.test(action)) return 'success';
    if (/加精|置顶/.test(action)) return 'warn';
    if (/编辑|修改|备注/.test(action)) return 'info';
    return 'neutral';
  }

  function openTarget(view: TargetView, logType: string) {
    if (view.portrait) {
      const seed = data.getUserSeed(view.portrait);
      const fallbackName =
        view.name && !/^tb\.1\./i.test(view.name) && view.name !== '未知对象' ? view.name : undefined;
      data.seedUser({
        portrait: view.portrait,
        nick_name: seed?.nick_name || fallbackName,
        user_name: seed?.user_name,
      });
      ui.openProfile(view.portrait);
      return;
    }
    if (isNumeric(view.raw)) {
      if (logType === 'user') {
        ui.openProfile(view.raw);
      } else {
        const tid = Number(view.raw);
        if (Number.isSafeInteger(tid) && tid > 0) workspace.openThread({ tid, fid });
      }
    }
  }
</script>

<div class="flex flex-wrap items-center gap-2.5 px-5 pt-4 pb-2 max-md:px-4">
  <Segmented bind:value={kind} label="日志类型" options={[{ value: 'post', label: '帖子处理' }, { value: 'user', label: '用户处理' }]} />
  <div class="ml-auto flex flex-wrap items-center gap-2 max-sm:ml-0 max-sm:w-full">
    <Select
      class="w-auto min-w-28 max-w-36"
      ariaLabel="按操作类型筛选"
      title="按操作类型筛选"
      bind:value={actionFilter}
      options={[{ value: '', label: '全部操作' }, ...actionTypes.map((act) => ({ value: act, label: act }))]}
    />
    <input
      class="field w-44 max-sm:min-w-0 max-sm:flex-1"
      type="search"
      aria-label="搜索吧务日志"
      placeholder="搜操作人、对象或详情"
      bind:value={keyword}
    />
  </div>
</div>
{#if !list.loaded}
  {#if list.error}<State title="日志加载失败" text={list.error} retry={() => list.reload()} />{:else}<State loading />{/if}
{:else if !list.rows.length}<State icon={ScrollText} title="暂无记录" />
{:else if !filteredRows.length}<State icon={ScrollText} title="暂无相关日志" />
{:else}
  <ul class="transition-opacity {list.loading ? 'opacity-70' : ''}">
    {#each filteredRows as row, rowIdx (`${row.id}#${rowIdx}`)}
      {const target = $derived(targetOf(row))}
      <li class="border-b border-line px-5 py-3 text-sm max-md:px-4">
        <div class="flex items-center gap-2">
          <span class="min-w-0 truncate font-medium text-ink">{row.operator}</span>
          {#if row.action}<Badge tone={actionTone(row.action)}>{row.action}</Badge>{/if}
          <time class="ml-auto shrink-0 text-xs text-ink-3 tabular-nums">{fullTimeBeijing(row.operated_at)}</time>
        </div>
        <div class="mt-1 min-w-0">
          {#if target.portrait}
            {#if target.name}
              <button
                type="button"
                class="max-w-full truncate text-left text-[13px] font-medium text-ink-2 hover:text-accent-text"
                onclick={() => openTarget(target, row.log_type)}
              >{target.name}</button>
            {:else}
              <button
                type="button"
                class="max-w-full truncate text-left font-mono text-[11px] text-ink-3/80 hover:text-accent-text"
                title={target.raw}
                onclick={() => openTarget(target, row.log_type)}
              >{target.raw.length > 24 ? `${target.raw.slice(0, 24)}…` : target.raw}</button>
            {/if}
          {:else if isNumeric(target.raw)}
            <button
              type="button"
              class="max-w-full truncate text-left text-[13px] font-medium text-ink-2 hover:text-accent-text"
              onclick={() => openTarget(target, row.log_type)}
            >{target.name}</button>
          {:else}
            <span class="truncate text-[13px] font-medium text-ink-2">{target.name}</span>
          {/if}
        </div>
        {#if row.detail}
          <p class="read mt-0.5 line-clamp-2 text-[13px] leading-snug text-ink-3">{row.detail}</p>
        {/if}
      </li>
    {/each}
  </ul>
  <MoreRows {list} />
{/if}
