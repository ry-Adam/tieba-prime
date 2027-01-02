<script lang="ts">
  import ChevronRight from 'lucide-svelte/icons/chevron-right';
  import ClipboardList from 'lucide-svelte/icons/clipboard-list';
  import Inbox from 'lucide-svelte/icons/inbox';
  import LogIn from 'lucide-svelte/icons/log-in';
  import RefreshCw from 'lucide-svelte/icons/refresh-cw';
  import Repeat from 'lucide-svelte/icons/repeat';
  import ScanSearch from 'lucide-svelte/icons/scan-search';
  import ShieldCheck from 'lucide-svelte/icons/shield-check';
  import X from 'lucide-svelte/icons/x';
  import { api, errorText } from '$lib/api';
  import Avatar from '$lib/components/ui/Avatar.svelte';
  import Badge from '$lib/components/ui/Badge.svelte';
  import PullToRefresh from '$lib/components/ui/PullToRefresh.svelte';
  import Switch from '$lib/components/ui/Switch.svelte';
  import { data } from '$lib/stores/data.svelte';
  import { progress } from '$lib/stores/progress.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import { workspace } from '$lib/stores/workspace.svelte';
  import type { Forum } from '$lib/types';
  import { uniqueKey } from '$lib/utils/dedupe';
  import { forumTitle } from '$lib/utils/format';
  import { bawuRole } from '$lib/utils/labels';

  $effect(() => {
    data.accounts.ensure();
    data.forums.ensure();
    void data.loadPatrolStatus();
    data.presets.ensure();
    data.loops.ensure();
  });

  let refreshing = $state(false);
  let togglingFid = $state<number | null>(null);
  const account = $derived(data.defaultAccount);
  const manualSyncText = $derived(account ? progress.forumSyncText(account.id) : '');

  async function refreshHub() {
    await Promise.allSettled([
      data.accounts.load(),
      data.forums.load(),
      data.loadPatrolStatus(true),
      data.presets.load(),
      data.loops.load(),
    ]);
  }

  async function syncManualForums() {
    if (refreshing || !account) return;
    refreshing = true;
    progress.beginManualForumSync(account.id);
    try {
      const list = await api.syncForums(account.id);
      await refreshHub();
      const managed = list.filter((f) => f.bawu_role !== 'none').length;
      ui.toast(`同步完成：共 ${list.length} 个贴吧（管辖 ${managed} 个）`, 'success');
    } catch (e) {
      progress.dismissForumSync();
      ui.toast(errorText(e), 'danger');
    } finally {
      refreshing = false;
    }
  }

  async function toggleForumPatrol(forum: Forum, enabled: boolean) {
    if (togglingFid === forum.fid) return;
    togglingFid = forum.fid;
    try {
      const updated = await api.updateForum(forum.fid, { patrol_enabled: enabled });
      data.forums.value = data.forums.value.map((f) => (f.fid === updated.fid ? updated : f));
      ui.toast(
        enabled ? `已开启「${forumTitle(forum.fname)}」自动巡检` : `已关闭「${forumTitle(forum.fname)}」自动巡检`,
        'success',
      );
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      togglingFid = null;
    }
  }

  const managedForums = $derived(data.managed);
  const patrolEnabledCount = $derived(managedForums.filter((f) => f.patrol_enabled).length);
  const patrolRunning = $derived(!(data.patrolStatus?.paused ?? false));
  const activeLoopCount = $derived(data.loops.value.filter((t) => t.status === 'active').length);

  function openPatrolSettings(fid?: number) {
    ui.rulesScope = 'forum_patrol';
    ui.rulesForumFid = fid ?? managedForums[0]?.fid ?? 0;
    workspace.openPage('rules');
  }

  type HubItem = {
    id: string;
    label: string;
    icon: typeof Inbox;
    tone: string;
    badgeText?: string;
    badgeTone?: 'neutral' | 'accent' | 'success' | 'warn' | 'danger' | 'info';
    countDot?: number;
    run: () => void;
  };

  type HubGroup = {
    id: string;
    title: string;
    items: HubItem[];
  };

  const patrolBadge = $derived<{ text: string; tone: 'neutral' | 'success' | 'warn' }>(
    patrolEnabledCount > 0
      ? patrolRunning
        ? { text: `${patrolEnabledCount} 吧自动巡检中`, tone: 'success' }
        : { text: '自动巡检已暂停', tone: 'warn' }
      : { text: '自动巡检未开启', tone: 'neutral' },
  );

  const groups = $derived.by((): HubGroup[] => [
    {
      id: 'triage',
      title: '日常处理',
      items: [
        {
          id: 'inbox',
          label: '待审箱',
          icon: Inbox,
          tone: 'bg-danger-soft text-danger-text',
          countDot: data.pending > 0 ? data.pending : undefined,
          run: () => workspace.openPage('inbox'),
        },
        {
          id: 'patrol-rules',
          label: '自动巡检与吧规',
          icon: ScanSearch,
          tone: 'bg-accent-soft text-accent-text',
          badgeText: patrolBadge.text,
          badgeTone: patrolBadge.tone,
          run: () => openPatrolSettings(),
        },
        {
          id: 'batch',
          label: '批量封禁与循封',
          icon: Repeat,
          tone: 'bg-warn-soft text-warn-text',
          badgeText: activeLoopCount > 0 ? `循封中 ${activeLoopCount}` : undefined,
          badgeTone: 'warn',
          run: () => workspace.openPage('batch'),
        },
        {
          id: 'audit',
          label: '操作记录与保护名单',
          icon: ClipboardList,
          tone: 'bg-sunken text-ink-2',
          run: () => workspace.openSettings('audit'),
        },
      ],
    },
  ]);
</script>

<PullToRefresh class="scroll-y h-full bg-bg" onRefresh={refreshHub}>
  <div class="mx-auto max-w-[720px] space-y-5 px-5 pt-5 pb-[calc(32px+env(safe-area-inset-bottom))] max-md:space-y-3.5 max-md:px-3.5 max-md:pt-3">
    <header class="flex flex-wrap items-center justify-between gap-3 px-1 max-md:justify-end">
      <h1 class="min-w-0 text-lg font-semibold text-ink max-md:hidden">吧务工作台</h1>
      <button
        type="button"
        class="btn h-8 shrink-0 px-2.5 text-xs"
        disabled={refreshing || !account}
        aria-label="同步关注贴吧与吧务身份"
        onclick={() => void syncManualForums()}
      >
        <RefreshCw size={14} class={manualSyncText && !progress.forumSync?.done ? 'animate-spin' : ''} />
        <span>同步贴吧</span>
      </button>
    </header>

    {#if manualSyncText}
      <div class="flex items-center gap-2 rounded-lg border border-line bg-panel px-3 py-1.5 text-xs text-ink-2" role="status">
        <span class="min-w-0 flex-1 truncate">{manualSyncText}</span>
        {#if progress.forumSync?.done}
          <button type="button" class="shrink-0 text-ink-3 hover:text-ink" aria-label="收起提示" onclick={() => progress.dismissForumSync()}>
            <X size={12} />
          </button>
        {/if}
      </div>
    {/if}

    <section class="overflow-hidden rounded-2xl border border-line bg-panel">
      {#if data.forums.error}
        <div
          class="flex items-start gap-3 rounded-xl border border-danger/30 bg-danger-soft/50 p-4 text-danger-text"
          role="alert"
          data-testid="mod-hub-forums-error"
        >
          <span class="flex size-9 shrink-0 items-center justify-center rounded-xl bg-danger-soft text-danger-text">
            <ShieldCheck size={18} />
          </span>
          <div class="min-w-0 flex-1">
            <p class="text-sm font-medium">管辖贴吧加载失败</p>
            <p class="mt-0.5 text-xs leading-relaxed opacity-90">{data.forums.error}</p>
            <button
              type="button"
              class="btn mt-3 h-8 border-danger/30 bg-panel px-3 text-xs text-danger-text hover:bg-danger-soft"
              onclick={() => void refreshHub()}
            >
              <RefreshCw size={13} />重试
            </button>
          </div>
        </div>
      {:else if !data.forums.loaded}
        <div class="space-y-2.5 p-4" aria-busy="true" aria-label="正在加载管辖贴吧">
          <span class="block h-4 w-32 skeleton rounded-sm"></span>
          <span class="block h-10 w-full skeleton rounded-xl"></span>
        </div>
      {:else if managedForums.length > 0}
        <div class="flex flex-wrap items-center justify-between gap-2 border-b border-line px-4 py-2.5">
          <h2 class="text-sm font-medium text-ink">
            管辖贴吧
            <span class="ml-1 text-xs font-normal text-ink-3 tabular-nums">{managedForums.length}</span>
          </h2>
          <div class="flex items-center gap-2 text-xs text-ink-3">
            {#if data.pending > 0}
              <button
                type="button"
                class="inline-flex items-center gap-1 rounded-full bg-danger-soft px-2.5 py-0.5 font-medium text-danger-text transition-opacity hover:opacity-85 max-md:min-h-9 pointer-coarse:min-h-9"
                onclick={() => workspace.openPage('inbox')}
              >
                待审 {data.pending} 条
              </button>
            {:else}
              <span>待审 0 条</span>
            {/if}
          </div>
        </div>
        <ul class="divide-y divide-line">
          {#each managedForums as forum, __i (uniqueKey(forum.fid, __i))}
            <li class="flex flex-wrap items-center gap-x-2.5 gap-y-2 px-4 py-2.5">
              <div class="flex min-w-0 flex-1 items-center gap-2.5 max-sm:basis-full">
                <Avatar src={forum.avatar_url} name={forum.fname} size={26} square />
                <div class="min-w-0 flex-1">
                  <div class="flex flex-wrap items-center gap-1.5">
                    <span class="truncate text-sm font-medium text-ink">{forumTitle(forum.fname)}</span>
                    <span class="shrink-0 text-[11px] text-ink-3">{bawuRole[forum.bawu_role]}</span>
                    <Badge tone={forum.patrol_enabled ? (patrolRunning ? 'success' : 'warn') : 'neutral'}>
                      {forum.patrol_enabled ? (patrolRunning ? '巡检中' : '已暂停') : '未开启'}
                    </Badge>
                  </div>
                </div>
              </div>
              <div class="flex shrink-0 items-center gap-2 max-sm:w-full max-sm:justify-end">
                <Switch
                  checked={forum.patrol_enabled}
                  disabled={togglingFid === forum.fid}
                  label="切换 {forumTitle(forum.fname)} 自动巡检"
                  onchange={(on) => void toggleForumPatrol(forum, on)}
                />
                <button
                  type="button"
                  class="btn h-7 px-2.5 text-xs max-md:min-h-9 pointer-coarse:min-h-9"
                  onclick={() => openPatrolSettings(forum.fid)}
                >
                  自动巡检设置
                </button>
                <button
                  type="button"
                  class="btn btn-quiet h-7 px-2 text-xs text-ink-2 max-md:min-h-9 pointer-coarse:min-h-9"
                  onclick={() => workspace.openForum(forum.fid, forum.fname, 'blocks')}
                >
                  吧务
                </button>
                <button
                  type="button"
                  class="btn btn-quiet h-7 px-2 text-xs text-ink-2 max-md:min-h-9 pointer-coarse:min-h-9"
                  onclick={() => workspace.openForum(forum.fid, forum.fname)}
                >
                  进吧
                </button>
              </div>
            </li>
          {/each}
        </ul>
      {:else}
        <div class="flex items-start gap-3 p-4">
          <span class="flex size-9 shrink-0 items-center justify-center rounded-xl bg-sunken text-ink-2">
            <ShieldCheck size={18} />
          </span>
          <div class="min-w-0 flex-1">
            <p class="text-sm font-medium text-ink">
              {account ? '当前账号暂无管辖贴吧' : '登录后显示管辖贴吧'}
            </p>
            <div class="mt-3 flex flex-wrap gap-2">
              {#if !account}
                <button type="button" class="btn btn-primary h-8 px-3 text-xs" onclick={() => ui.openLogin()}>
                  <LogIn size={13} />登录账号
                </button>
              {:else}
                <button type="button" class="btn h-8 px-3 text-xs" disabled={refreshing} onclick={() => void syncManualForums()}>
                  同步贴吧
                </button>
                <button type="button" class="btn btn-quiet h-8 px-3 text-xs" onclick={() => workspace.openSettings('accounts')}>
                  切换账号
                </button>
              {/if}
            </div>
          </div>
        </div>
      {/if}
    </section>

    {#each groups as group, __i (uniqueKey(group.id, __i))}
      <section>
        <h2 class="mb-2 px-1 text-xs font-medium tracking-wide text-ink-3">{group.title}</h2>
        <div class="divide-y divide-line overflow-hidden rounded-2xl border border-line bg-panel">
          {#each group.items as item, __i (uniqueKey(item.id, __i))}
            {const Icon = $derived(item.icon)}
            <button
              type="button"
              class="flex w-full items-center gap-3 px-4 py-3.5 text-left transition-colors hover:bg-hover active:bg-press"
              onclick={item.run}
            >
              <span class="flex size-8 shrink-0 items-center justify-center rounded-lg {item.tone}">
                <Icon size={16} />
              </span>
              <span class="min-w-0 flex-1 truncate text-[15px] font-medium text-ink">{item.label}</span>
              {#if item.countDot && item.countDot > 0}
                <span class="inline-flex h-5 min-w-5 shrink-0 items-center justify-center rounded-full bg-danger px-1.5 text-[11px] font-medium text-white tabular-nums">
                  {item.countDot > 99 ? '99+' : item.countDot}
                </span>
              {:else if item.badgeText}
                <Badge tone={item.badgeTone ?? 'neutral'}>{item.badgeText}</Badge>
              {/if}
              <ChevronRight size={15} class="shrink-0 text-ink-3" />
            </button>
          {/each}
        </div>
      </section>
    {/each}
  </div>
</PullToRefresh>
