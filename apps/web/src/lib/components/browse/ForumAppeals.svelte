<script lang="ts">
  import { untrack } from 'svelte';
  import { uniqueKey } from '$lib/utils/dedupe';
  import { SvelteSet } from 'svelte/reactivity';
  import Mail from 'lucide-svelte/icons/mail-check';
  import { api, errorText } from '$lib/api';
  import { data } from '$lib/stores/data.svelte';
  import { PagedList } from '$lib/stores/paged.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import type { UnblockAppeal } from '$lib/types';
  import { displayName, timeAgo } from '$lib/utils/format';
  import { portraitUrl } from '$lib/utils/links';
  import Avatar from '../ui/Avatar.svelte';
  import State from '../ui/State.svelte';
  import MoreRows from './MoreRows.svelte';

  let { fid, reload }: { fid: number; reload: number } = $props();
  const list = new PagedList<UnblockAppeal>((page) => api.appeals(fid, page), (row) => row.appeal_id, () => `appeals:${fid}`);
  let busy = $state(false);
  /** 正在原地确认的那一条 */
  let confirming = $state<{ id: number; refuse: boolean } | null>(null);
  const picked = new SvelteSet<number>();

  let shownFid = -1;
  $effect(() => {
    void [fid, reload];
    untrack(() => {
      if (fid !== shownFid) {
        list.reset();
        list.restore();
      }
      shownFid = fid;
      picked.clear();
      confirming = null;
      data.markForumAppealsSeen(fid);
      void list.reload();
    });
  });

  $effect(() => {
    if (!list.loading) {
      untrack(() => data.markForumAppealsSeen(fid));
    }
  });

  async function handle(ids: number[], refuse: boolean) {
    const target = fid;
    busy = true;
    try {
      await api.handleAppeals(target, ids, refuse);
      if (target === fid) {
        ids.forEach((id) => picked.delete(id));
        list.remove((r) => ids.includes(r.appeal_id));
      }
      void data.refreshModerationReminders(true);
      ui.toast(refuse ? `已驳回 ${ids.length} 条申诉` : `已通过 ${ids.length} 条申诉并解封`, 'success');
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      busy = false;
      confirming = null;
    }
  }

  async function handlePicked(refuse: boolean) {
    const ids = [...picked];
    const { ok } = await ui.ask({
      title: refuse ? `驳回选中的 ${ids.length} 条申诉？` : `通过选中的 ${ids.length} 条申诉？`,
      body: refuse ? '这些人会继续处于封禁中。' : '这些人会立刻解封，可以在本吧发言。',
      okLabel: refuse ? '全部驳回' : '全部通过并解封',
      danger: refuse,
    });
    if (ok) await handle(ids, refuse);
  }
</script>

{#if !list.loaded}
  {#if list.error}<State title="申诉列表加载失败" text={list.error} retry={() => list.reload()} />{:else}<State loading />{/if}
{:else if !list.rows.length && list.ended}<State icon={Mail} title="暂无待处理申诉" />
{:else}
  <div class="sticky top-0 z-20 flex h-12 items-center gap-2 border-b border-line bg-panel px-5 text-sm max-md:px-4">
    <label class="mr-auto flex min-h-9 items-center gap-2.5">
      <input
        type="checkbox"
        checked={list.rows.length > 0 && picked.size === list.rows.length}
        indeterminate={picked.size > 0 && picked.size < list.rows.length}
        onchange={(e) => (e.currentTarget.checked ? list.rows.forEach((r) => picked.add(r.appeal_id)) : picked.clear())}
      />
      {picked.size ? `已选 ${picked.size} 条` : '全选'}
    </label>
    {#if picked.size}
      <button class="btn" disabled={busy} onclick={() => handlePicked(true)}>驳回所选</button>
      <button class="btn btn-primary" disabled={busy} onclick={() => handlePicked(false)}>通过所选</button>
    {/if}
  </div>
  <ul class="transition-opacity {list.loading ? 'opacity-70' : ''}">
    {#each list.rows as row, __i (uniqueKey(row.appeal_id, __i))}
      <li class="flex gap-3 border-b border-line px-5 py-3.5 max-md:px-4">
        <label class="-m-2.5 h-fit p-2.5">
          <input
            type="checkbox"
            class="mt-2 block"
            aria-label="选择 {displayName(row)} 的申诉"
            checked={picked.has(row.appeal_id)}
            onchange={(e) => (e.currentTarget.checked ? picked.add(row.appeal_id) : picked.delete(row.appeal_id))}
          />
        </label>
        <button
          type="button"
          class="shrink-0 rounded-full focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent"
          aria-label={`查看 ${displayName(row)} 的资料`}
          onclick={() => {
            data.seedUser({
              portrait: row.portrait,
              nick_name: row.nick_name,
              avatar_url: portraitUrl(row.portrait),
            });
            ui.openProfile(row.portrait);
          }}
        >
          <Avatar src={portraitUrl(row.portrait)} name={displayName(row)} size={32} />
        </button>
        <div class="min-w-0 flex-1">
          <div class="flex items-baseline gap-2">
            <button
              class="truncate font-medium hover:text-accent-text pointer-coarse:-my-2 pointer-coarse:py-2"
              onclick={() => {
                data.seedUser({
                  portrait: row.portrait,
                  nick_name: row.nick_name,
                  avatar_url: portraitUrl(row.portrait),
                });
                ui.openProfile(row.portrait);
              }}>{displayName(row)}</button
            >
            <time class="ml-auto shrink-0 text-xs text-ink-3">{timeAgo(row.appeal_time)}</time>
          </div>
          <p class="read mt-1">{row.appeal_reason || '（没有填写理由）'}</p>
          <p class="mt-1 text-xs text-ink-3">{row.punisher_name} 封禁 {row.punish_day} 天{row.punish_reason ? `，原因：${row.punish_reason}` : ''}</p>
          <div class="mt-2.5 flex flex-wrap items-center gap-2">
            {#if confirming?.id === row.appeal_id}
              {const refuse = $derived(confirming.refuse)}
              <span class="text-sm text-ink-2" role="status">{refuse ? '驳回后 TA 继续处于封禁中，确定吗？' : '通过后 TA 会立刻解封，确定吗？'}</span>
              <button class="btn {refuse ? 'btn-danger' : 'btn-primary'}" disabled={busy} onclick={() => handle([row.appeal_id], refuse)}
                >{busy ? '正在处理…' : refuse ? '确定驳回' : '确定通过'}</button
              >
              <button class="btn btn-quiet" disabled={busy} onclick={() => (confirming = null)}>取消</button>
            {:else}
              <button class="btn" disabled={busy} onclick={() => (confirming = { id: row.appeal_id, refuse: false })}>通过并解封</button>
              <button class="btn btn-quiet" disabled={busy} onclick={() => (confirming = { id: row.appeal_id, refuse: true })}>驳回</button>
            {/if}
          </div>
        </div>
      </li>
    {/each}
  </ul>
  <MoreRows {list} />
{/if}
