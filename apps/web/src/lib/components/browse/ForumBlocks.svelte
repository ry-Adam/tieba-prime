<script lang="ts">
  import { untrack } from 'svelte';
  import { uniqueKey } from '$lib/utils/dedupe';
  import Ellipsis from 'lucide-svelte/icons/ellipsis';
  import Repeat from 'lucide-svelte/icons/repeat';
  import ShieldCheck from 'lucide-svelte/icons/shield-check';
  import UserRound from 'lucide-svelte/icons/user-round';
  import { api, errorText } from '$lib/api';
  import { data } from '$lib/stores/data.svelte';
  import { PagedList } from '$lib/stores/paged.svelte';
  import { swrCache } from '$lib/stores/swr-cache';
  import { ui } from '$lib/stores/ui.svelte';
  import { workspace } from '$lib/stores/workspace.svelte';
  import type { BanListEntry } from '$lib/types';
  import { displayName, fullTime } from '$lib/utils/format';
  import { portraitUrl } from '$lib/utils/links';
  import Avatar from '../ui/Avatar.svelte';
  import { openMenu } from '../ui/Menu.svelte';
  import State from '../ui/State.svelte';
  import MoreRows from './MoreRows.svelte';

  let { fid, reload }: { fid: number; reload: number } = $props();
  const idOf = (row: BanListEntry) => row.portrait || String(row.user_id);
  const list = new PagedList<BanListEntry>((page) => api.blocks(fid, page), idOf, () => `blocks:${fid}`);
  let busy = $state<string | null>(null);
  let filter = $state('');
  const shown = $derived(list.rows.filter((r) => `${r.nick_name}${r.user_name}`.toLowerCase().includes(filter.trim().toLowerCase())));

  let shownFid = -1;
  let shownScope = swrCache.scope;
  $effect(() => {
    const scope = swrCache.scope;
    void [fid, reload, scope];
    untrack(() => {
      if (fid !== shownFid || scope !== shownScope) {
        list.reset();
        list.restore();
      }
      shownFid = fid;
      shownScope = scope;
      void list.reload();
    });
  });

  async function unblock(row: BanListEntry) {
    const target = fid;
    const { ok } = await ui.ask({ title: `解封 ${displayName(row)}？`, body: '解封后 TA 可以立刻在本吧发言。', okLabel: '解封' });
    if (!ok) return;
    busy = idOf(row);
    try {
      await api.unblock({ account_id: null, fid: target, user_id: row.user_id, portrait: row.portrait });
      if (target === fid) list.remove((r) => idOf(r) === idOf(row));
      ui.toast(`已解封 ${displayName(row)}`, 'success');
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      busy = null;
    }
  }

  const profileTarget = (row: BanListEntry) =>
    row.portrait.trim() || row.user_name.trim() || (row.user_id > 0 ? String(row.user_id) : '');

  function openUserProfile(row: BanListEntry) {
    const q = profileTarget(row);
    if (!q) {
      ui.toast('该记录缺少用户标识，无法打开主页', 'info');
      return;
    }
    data.seedUser({
      portrait: row.portrait?.trim() || q,
      nick_name: row.nick_name,
      user_name: row.user_name,
    });
    ui.openProfile(q);
  }

  function toLoop(row: BanListEntry) {
    ui.loopDraft = {
      fid,
      portrait: row.portrait.trim(),
      name: displayName(row),
      userName: row.user_name?.trim() || undefined,
      userId: row.user_id > 0 ? row.user_id : undefined,
    };
    workspace.batchSection = 'loop';
    workspace.openPage('batch');
  }
</script>

{#if !list.loaded}
  {#if list.error}<State title="封禁名单加载失败" text={list.error} retry={() => list.reload()} />{:else}<State loading />{/if}
{:else if !list.rows.length && list.ended}<State icon={ShieldCheck} title="暂无封禁" />
{:else}
  <div class="flex items-center gap-3 px-5 pt-4 pb-2 max-md:px-4">
    <input class="field max-w-64" bind:value={filter} placeholder="筛选昵称或用户名" aria-label="筛选昵称或用户名" />
    <span class="ml-auto shrink-0 text-xs text-ink-3 tabular-nums">已加载 {list.rows.length} 人</span>
  </div>
  <ul class="transition-opacity {list.loading ? 'opacity-70' : ''}">
    {#each shown as row, __i (uniqueKey(idOf(row), __i))}
      <li class="flex items-center gap-2 border-b border-line px-5 py-2.5 max-md:px-4">
        <button class="flex min-w-0 flex-1 items-center gap-3 text-left" onclick={() => openUserProfile(row)}>
          <Avatar src={portraitUrl(row.portrait)} name={displayName(row)} size={36} />
          <span class="min-w-0">
            <span class="block truncate font-medium">{displayName(row)}</span>
            <span class="block text-xs text-ink-3 tabular-nums">封禁 {row.day} 天 · {fullTime(row.block_time)}</span>
          </span>
        </button>
        <button class="btn" disabled={busy === idOf(row)} onclick={() => unblock(row)}>解封</button>
        <button
          class="btn btn-quiet btn-icon"
          aria-label="对 {displayName(row)} 进行更多操作"
          onclick={(e) =>
            openMenu(e, [
              { label: '查看档案', icon: UserRound, run: () => openUserProfile(row) },
              { label: '转为循环封禁', icon: Repeat, run: () => toLoop(row) },
            ])}><Ellipsis size={16} /></button
        >
      </li>
    {:else}<li><State compact text={list.ended ? '暂无相关用户' : '已加载的名单里暂无相关用户'} /></li>{/each}
  </ul>
  <MoreRows {list} />
{/if}
