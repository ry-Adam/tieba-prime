<script lang="ts">
  import ChevronDown from 'lucide-svelte/icons/chevron-down';
  import { uniqueKey } from '$lib/utils/dedupe';
  import ShieldBan from 'lucide-svelte/icons/shield-ban';
  import Trash2 from 'lucide-svelte/icons/trash-2';
  import { api, errorText } from '$lib/api';
  import { data } from '$lib/stores/data.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import type { BlockResult, UserCard, UserForumStatus } from '$lib/types';
  import { displayName, forumTitle } from '$lib/utils/format';
  import { workspace } from '$lib/stores/workspace.svelte';
  import { bawuRole, MAX_BAN_DAYS, type Tone } from '$lib/utils/labels';
  import { formatBlockDetailLine, formatBlockRemaining } from './profile-helpers';
  import Avatar from '../ui/Avatar.svelte';
  import Badge from '../ui/Badge.svelte';
  import BanReasonField from '../ui/BanReasonField.svelte';
  import DaysPicker from '../ui/DaysPicker.svelte';
  import Switch from '../ui/Switch.svelte';
  import LazyView from '../shell/LazyView.svelte';

  const loadPurgeUserModal = () => import('./PurgeUserModal.svelte');
  let purgeForum = $state<ReturnType<typeof data.forum>>(undefined);
  let blockSeq = 0;

  interface Props {
    card: UserCard;
    open?: boolean;
    /** 从「管理」点进来时，直接勾上正在逛的那个吧 */
    preselect?: boolean;
    onrefresh: () => Promise<void>;
  }
  let { card, open = false, preselect = false, onrefresh }: Props = $props();

  // svelte-ignore state_referenced_locally
  let expanded = $state(open);
  /** 打开档案时正在逛的吧 */
  const hereFid = $derived(workspace.active.kind === 'forum' || workspace.active.kind === 'thread' ? (workspace.active.fid ?? null) : null);
  // svelte-ignore state_referenced_locally
  let picked = $state<number[]>(preselect && hereFid !== null ? [hereFid] : []);
  let days = $state(1);
  let reason = $state('');
  let loop = $state(false);
  let busy = $state(false);
  let results = $state<BlockResult[]>([]);
  let trackedPortrait = $state('');

  $effect(() => {
    const portrait = card.portrait;
    if (trackedPortrait && trackedPortrait !== portrait) {
      picked = preselect && hereFid !== null ? [hereFid] : [];
      days = 1;
      reason = '';
      loop = false;
      results = [];
      purgeForum = undefined;
      blockSeq += 1;
      busy = false;
    }
    trackedPortrait = portrait;
  });

  const forums = $derived(card.managed_forum_statuses.toSorted((a, b) => Number(b.fid === hereFid) - Number(a.fid === hereFid)));
  const selectedAccount = $derived(data.defaultAccount);
  const isSvip = $derived(!!selectedAccount?.is_svip);
  const detectedMaxDays = $derived(
    selectedAccount
      ? selectedAccount.is_svip
        ? MAX_BAN_DAYS
        : Math.min(selectedAccount.max_block_days || 10, MAX_BAN_DAYS)
      : 10,
  );
  const whitelisted = $derived(card.local_note?.is_whitelisted ?? false);
  const blockedCount = $derived(forums.filter((f) => f.is_blocked).length);

  /** 不能封的原因；为空表示可以选 */
  function barrier(status: UserForumStatus): string | null {
    if (status.is_target_bawu) return '吧务保护';
    if (whitelisted || status.is_whitelisted) return '白名单';
    return null;
  }
  const usable = $derived(forums.filter((f) => !barrier(f)));
  const chosen = $derived(usable.filter((f) => picked.includes(f.fid)));
  const purgeTarget = $derived.by(() => {
    if (chosen.length === 1) return chosen[0];
    if (picked.length === 1) return forums.find((f) => f.fid === picked[0]) ?? null;
    if (hereFid !== null) {
      const here = forums.find((f) => f.fid === hereFid);
      if (here) return here;
    }
    return forums.length === 1 ? forums[0] : null;
  });

  function states(status: UserForumStatus): Array<{ label: string; tone: Tone }> {
    const list: Array<{ label: string; tone: Tone }> = [];
    if (status.is_blocked) {
      const rem = formatBlockRemaining(status);
      list.push({ label: rem ? `封禁中 · ${rem}` : '封禁中', tone: 'danger' });
    }
    if (status.loop_ban_task_id) list.push({ label: '循封中', tone: 'warn' });
    const guard = barrier(status);
    if (guard) list.push({ label: guard, tone: 'warn' });
    return list.length ? list : [{ label: '正常', tone: 'neutral' }];
  }

  const toggle = (fid: number, on: boolean) => (picked = on ? [...picked, fid] : picked.filter((x) => x !== fid));

  async function block() {
    if (busy || !chosen.length) return;
    const targetPortrait = card.portrait;
    const targetName = displayName(card);
    const targetFids = chosen.map((f) => f.fid);
    const banDays = days;
    const banLoop = loop;
    const banReason = reason.trim();
    const forumNames = chosen.map((f) => forumTitle(f.fname)).join('、');
    const { ok } = await ui.ask({
      title: `确认在 ${targetFids.length} 个吧封禁 ${targetName} ${banDays} 天${banLoop ? '并开启循环封禁' : ''}？`,
      body: `目标贴吧：${forumNames}${banReason ? `\n封禁理由：${banReason}` : ''}${banLoop ? '\n到期后将自动续封。' : ''}`,
      okLabel: banLoop ? '确认封禁并循封' : '确认封禁',
      danger: true,
    });
    if (!ok || busy || card.portrait !== targetPortrait) return;
    const mySeq = ++blockSeq;
    busy = true;
    results = [];
    try {
      const nextResults = await api.block({
        account_id: null,
        fids: targetFids,
        target: targetPortrait,
        day: banDays,
        reason: banReason,
        flag_mode: null,
        also_add_loop_ban: banLoop,
        loop_interval_hours: null,
      });
      if (mySeq !== blockSeq || card.portrait !== targetPortrait) return;
      results = nextResults;
      const failed = results.filter((r) => !r.ok);
      if (failed.length) {
        picked = failed.map((r) => r.fid);
        ui.toast(`${results.length - failed.length} 个吧成功，${failed.length} 个吧失败`, 'danger');
      } else {
        ui.toast(`已在 ${results.length} 个吧封禁 ${targetName} ${banDays} 天`, 'success');
        picked = [];
      }
      if (banLoop) void data.loops.load();
      await onrefresh();
    } catch (e) {
      if (mySeq !== blockSeq || card.portrait !== targetPortrait) return;
      ui.toast(errorText(e), 'danger');
    } finally {
      if (mySeq === blockSeq) busy = false;
    }
  }

  async function unblock(status: UserForumStatus) {
    if (busy) return;
    const task = status.loop_ban_task_id;
    const onlyLoop = !status.is_blocked && !!task;
    if (!status.is_blocked && !task) return;

    const answer = onlyLoop
      ? await ui.ask({
          title: `暂停在${forumTitle(status.fname)}的循环封禁？`,
          body: `目标：${displayName(card)}，暂停后到期不再自动续封。`,
          okLabel: '暂停循封',
        })
      : await ui.ask({
          title: `在${forumTitle(status.fname)}解封 ${displayName(card)}？`,
          body: task ? 'TA 还在循环封禁中，不暂停的话下次续封时会再次被封。' : undefined,
          okLabel: '解封',
          option: task ? { label: '同时暂停循环封禁', checked: true } : undefined,
        });
    if (!answer.ok) return;

    const shouldPause = !!task && (onlyLoop || !!answer.option);
    const shouldUnblock = status.is_blocked;
    if (!shouldPause && !shouldUnblock) return;

    busy = true;
    results = results.filter((r) => r.fid !== status.fid);
    let loopPaused = false;
    try {
      // 先停循封再解封，避免两步之间正好触发续封
      if (shouldPause && task) {
        await api.updateLoopBan(task, { status: 'paused' });
        loopPaused = true;
      }
      if (shouldUnblock) {
        await api.unblock({ account_id: null, fid: status.fid, user_id: card.user_id, portrait: card.portrait });
      }
      ui.toast(
        onlyLoop ? `已暂停在${forumTitle(status.fname)}的循环封禁` : `已在${forumTitle(status.fname)}解封`,
        'success',
      );
      if (shouldPause) void data.loops.load();
      await onrefresh();
    } catch (e) {
      const msg = errorText(e);
      results = [
        ...results.filter((r) => r.fid !== status.fid),
        {
          fid: status.fid,
          fname: status.fname,
          portrait: card.portrait,
          nick_name: displayName(card),
          day: 0,
          ok: false,
          error_code: null,
          message: onlyLoop ? `暂停循封失败：${msg}` : `解封失败：${msg}`,
        },
      ];
      ui.toast(msg, 'danger');
      if (loopPaused) {
        void data.loops.load();
        await onrefresh();
      }
    } finally {
      busy = false;
    }
  }
</script>

<section class="card overflow-hidden">
  <button class="flex w-full items-center gap-2.5 px-4 py-3 text-left hover:bg-hover" aria-expanded={expanded} onclick={() => (expanded = !expanded)}>
    <ShieldBan size={17} class="text-ink-2" />
    <span class="font-medium">管理</span>
    <span class="ml-auto text-sm text-ink-3">{blockedCount ? `${blockedCount} 个吧封禁中` : `可管理 ${forums.length} 个吧`}</span>
    <ChevronDown size={16} class="text-ink-3 transition-transform {expanded ? 'rotate-180' : ''}" />
  </button>

  {#if expanded}
    <div class="border-t border-line">
      {#if forums.length > 1}
        <label class="flex items-center gap-3 px-4 py-2 text-sm text-ink-2">
          <input
            type="checkbox"
            disabled={!usable.length}
            checked={usable.length > 0 && chosen.length === usable.length}
            indeterminate={chosen.length > 0 && chosen.length < usable.length}
            onchange={(e) => (picked = e.currentTarget.checked ? usable.map((f) => f.fid) : [])}
          />选择全部可封的吧
        </label>
      {/if}
      <ul>
        {#each forums as status, __i (uniqueKey(status.fid, __i))}
          {const disabled = $derived(!!barrier(status))}
          {const result = $derived(results.find((r) => r.fid === status.fid))}
          {const onlyLoop = $derived(!status.is_blocked && !!status.loop_ban_task_id)}
          <li class="border-t border-line first:border-0">
            <div class="flex items-center gap-2 py-2.5 pr-3 pl-4">
              <label class="flex min-w-0 flex-1 items-center gap-2.5 {disabled ? 'cursor-default' : ''}">
                <input
                  type="checkbox"
                  class="shrink-0"
                  {disabled}
                  checked={!disabled && picked.includes(status.fid)}
                  onchange={(e) => toggle(status.fid, e.currentTarget.checked)}
                />
                <Avatar src={data.forum(status.fid)?.avatar_url ?? ''} name={status.fname} size={26} square />
                <span class="flex min-w-0 flex-1 items-center gap-1.5 {disabled ? 'opacity-65' : ''}">
                  <span class="min-w-0 truncate text-sm font-medium">{forumTitle(status.fname)}</span>
                  {#if status.fid === hereFid}
                    <Badge tone="info">当前吧</Badge>
                  {/if}
                  <span class="shrink-0 text-xs text-ink-3">{bawuRole[status.bawu_role]}</span>
                </span>
              </label>
              {#if status.is_blocked || status.loop_ban_task_id}
                <button
                  type="button"
                  class="btn btn-quiet h-7 shrink-0 px-2.5 text-xs pointer-coarse:min-h-9"
                  disabled={busy}
                  onclick={() => void unblock(status)}
                >
                  {onlyLoop ? '停循封' : '解封'}
                </button>
              {/if}
            </div>
            <div class="-mt-1 flex flex-wrap items-center gap-1.5 pr-4 pb-2.5 pl-11">
              {#each states(status) as state, __i (uniqueKey(state.label, __i))}<Badge tone={state.tone}>{state.label}</Badge>{/each}
            </div>
            {#if status.is_blocked && formatBlockDetailLine(status)}
              <p
                class="mx-4 mb-2.5 ml-11 rounded-lg bg-danger/8 px-2.5 py-1.5 text-[11px] leading-snug text-danger-text tabular-nums"
                data-testid="moderate-block-remaining"
              >
                {formatBlockDetailLine(status)}
              </p>
            {/if}
            {#if result && !result.ok}<p class="pr-4 pb-2.5 pl-11 text-xs text-danger-text">{result.message || '操作失败'}</p>{/if}
          </li>
        {/each}
      </ul>
      <div class="flex flex-col gap-3 border-t border-line p-4">
        <div class="flex items-center gap-2 text-xs text-ink-3">
          <span>封禁天数</span>
          {#if isSvip}
            <span class="svip-badge">SVIP</span>
            <span class="tabular-nums">1~90 天</span>
          {/if}
        </div>
        <DaysPicker bind:value={days} max={MAX_BAN_DAYS} detectedMax={detectedMaxDays} />
        <BanReasonField bind:value={reason} compact testId="moderate-ban-reason" />
        <div class="flex items-center gap-3 text-sm">
          <span class="flex-1">到期自动续封</span>
          <Switch bind:checked={loop} label="到期自动续封" />
        </div>
        <button type="button" class="btn btn-danger h-10" disabled={busy || !chosen.length} onclick={block}>
          {#if busy}正在处理…{:else if chosen.length}在 {chosen.length} 个吧封禁 {days} 天{loop ? '并循封' : ''}{:else}先选择贴吧{/if}
        </button>
        {#if purgeTarget && data.forum(purgeTarget.fid)}
          <div class="border-t border-line pt-2.5">
            <button
              type="button"
              class="btn btn-quiet w-full justify-center gap-1.5 text-xs text-ink-2 hover:text-danger-text max-md:min-h-10 pointer-coarse:min-h-10"
              data-testid="moderate-purge-history-btn"
              onclick={() => (purgeForum = data.forum(purgeTarget.fid))}
            >
              <Trash2 size={13} />清理 TA 在{forumTitle(purgeTarget.fname)}的发言历史…
            </button>
          </div>
        {/if}
      </div>
    </div>
  {/if}
</section>

{#if purgeForum}
  <LazyView
    loader={loadPurgeUserModal}
    props={{ forum: purgeForum, portrait: card.portrait, nickName: displayName(card), onclose: () => (purgeForum = undefined) }}
    fallback="none"
  />
{/if}
