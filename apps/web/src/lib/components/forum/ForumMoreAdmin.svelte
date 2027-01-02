<script lang="ts">
  import Select from '$lib/components/ui/Select.svelte';
  import Download from 'lucide-svelte/icons/download';
  import { uniqueKey } from '$lib/utils/dedupe';
  import RotateCcw from 'lucide-svelte/icons/rotate-ccw';
  import ShieldAlert from 'lucide-svelte/icons/shield-alert';
  import Trash2 from 'lucide-svelte/icons/trash-2';
  import { saveBlob } from '$lib/actions';
  import { ApiError, api } from '$lib/api';
  import { formatActionError } from '$lib/utils/error';
  import LazyView from '$lib/components/shell/LazyView.svelte';
  import Badge from '$lib/components/ui/Badge.svelte';
  import Segmented from '$lib/components/ui/Segmented.svelte';
  import State from '$lib/components/ui/State.svelte';
  import { data } from '$lib/stores/data.svelte';
  import { swrCache } from '$lib/stores/swr-cache';
  import { ui } from '$lib/stores/ui.svelte';
  import type {
    BawuStatsResponse,
    BlacklistSyncPreviewResponse,
    Forum,
    ForumBlacklistEntry,
    RecycleBinItem,
    RecycleBinRecoverItemResult,
  } from '$lib/types';
  import { forumTitle, timeAgo } from '$lib/utils/format';

  let { forum, reload = 0, onRecovered }: { forum: Forum; reload?: number; onRecovered?: () => void } = $props();

  const loadThreadBumpListPane = () => import('$lib/components/browse/ThreadBumpListPane.svelte');

  let subTab = $state<'recycle' | 'blacklist' | 'stats' | 'maintenance'>('recycle');
  let loading = $state(false);
  let busy = $state(false);

  type LoadError = { forbidden: boolean; title: string; detail: string };

  function toLoadError(err: unknown, fallbackTitle: string): LoadError {
    const msg = formatActionError(fallbackTitle, err);
    const forbidden =
      (err instanceof ApiError && err.status === 403) ||
      /权限不足|暂无权限|无权限|仅吧主|403/.test(msg);
    if (forbidden) {
      return {
        forbidden: true,
        title: '当前账号在本吧暂无查看权限',
        detail: '可能仅吧主可用',
      };
    }
    return {
      forbidden: false,
      title: fallbackTitle,
      detail: msg,
    };
  }

  // 回收站
  let recycleItems = $state<RecycleBinItem[]>([]);
  let recyclePage = $state(1);
  let recycleMore = $state(false);
  let recycleError = $state<LoadError | null>(null);
  let selectedKeys = $state<string[]>([]);
  let recoverResults = $state<RecycleBinRecoverItemResult[]>([]);

  // 黑名单
  let blacklist = $state<ForumBlacklistEntry[]>([]);
  let blacklistPage = $state(1);
  let blacklistMore = $state(false);
  let blacklistError = $state<LoadError | null>(null);
  let newPortrait = $state('');
  let newUserId = $state('');
  let syncTargetFids = $state<number[]>([]);
  let syncPreview = $state<BlacklistSyncPreviewResponse | null>(null);

  // 工作量统计
  let statsPages = $state(2);
  let stats = $state<BawuStatsResponse | null>(null);
  let statsError = $state<LoadError | null>(null);

  const otherManagedForums = $derived(
    data.forums.value.filter(
      (f) => f.fid !== forum.fid && (f.bawu_role === 'admin' || f.bawu_role === 'manager'),
    ),
  );

  const itemKey = (i: RecycleBinItem) => `${i.tid}:${i.pid}`;

  $effect(() => {
    void reload;
    if (reload === 0) return;
    if (subTab === 'recycle') void loadRecycle(recyclePage);
    else if (subTab === 'blacklist') void loadBlacklist(blacklistPage);
    else if (subTab === 'stats') void loadStats();
  });

  let recycleSeq = 0;
  let blacklistSeq = 0;
  let statsSeq = 0;

  async function loadRecycle(page = 1) {
    const mySeq = ++recycleSeq;
    const targetFid = forum.fid;
    const memo = `recycle:${targetFid}`;
    const cached = page === 1 ? swrCache.peek<{ items: RecycleBinItem[]; more: boolean }>(memo) : null;
    if (cached) {
      recycleItems = cached.items;
      recyclePage = 1;
      recycleMore = cached.more;
    }
    recycleError = null;
    loading = !cached;
    try {
      const res = await api.recycleBin(targetFid, page);
      if (mySeq !== recycleSeq || forum.fid !== targetFid) return;
      if (page === 1) swrCache.stash(memo, { items: res.items, more: Boolean(res.has_more) });
      recycleItems = res.items;
      recyclePage = page;
      recycleMore = Boolean(res.has_more);
      recycleError = null;
      const listed = new Set(res.items.map(itemKey));
      selectedKeys = selectedKeys.filter((k) => listed.has(k));
    } catch (e) {
      if (mySeq !== recycleSeq || forum.fid !== targetFid) return;
      if (e instanceof ApiError && e.code === 'cancelled') return;
      const err = toLoadError(e, '回收站加载失败');
      recycleError = err;
      if (err.forbidden) {
        recycleItems = [];
        selectedKeys = [];
      }
      if (!err.forbidden && recycleItems.length > 0) {
        ui.toast(err.detail, 'danger');
      }
    } finally {
      if (mySeq === recycleSeq) loading = false;
    }
  }

  async function loadBlacklist(page = 1) {
    const mySeq = ++blacklistSeq;
    const targetFid = forum.fid;
    const memo = `blacklist:${targetFid}`;
    const cached = page === 1 ? swrCache.peek<{ items: ForumBlacklistEntry[]; more: boolean }>(memo) : null;
    if (cached) {
      blacklist = cached.items;
      blacklistPage = 1;
      blacklistMore = cached.more;
    }
    blacklistError = null;
    loading = !cached;
    try {
      const res = await api.forumBlacklist(targetFid, page);
      if (mySeq !== blacklistSeq || forum.fid !== targetFid) return;
      if (page === 1) swrCache.stash(memo, { items: res.items, more: Boolean(res.has_more) });
      blacklist = res.items;
      blacklistPage = page;
      blacklistMore = Boolean(res.has_more);
      blacklistError = null;
    } catch (e) {
      if (mySeq !== blacklistSeq || forum.fid !== targetFid) return;
      if (e instanceof ApiError && e.code === 'cancelled') return;
      const err = toLoadError(e, '黑名单加载失败');
      blacklistError = err;
      if (err.forbidden) {
        blacklist = [];
      }
      if (!err.forbidden && blacklist.length > 0) {
        ui.toast(err.detail, 'danger');
      }
    } finally {
      if (mySeq === blacklistSeq) loading = false;
    }
  }

  async function loadStats() {
    const mySeq = ++statsSeq;
    const targetFid = forum.fid;
    const targetPages = statsPages;
    const memo = `stats:${targetFid}:${targetPages}`;
    const cached = swrCache.peek<BawuStatsResponse>(memo);
    if (cached) stats = cached;
    statsError = null;
    loading = !cached;
    try {
      const next = await api.bawuStats(targetFid, targetPages);
      if (mySeq !== statsSeq || forum.fid !== targetFid || statsPages !== targetPages) return;
      stats = next;
      swrCache.stash(memo, next);
      statsError = null;
    } catch (e) {
      if (mySeq !== statsSeq || forum.fid !== targetFid) return;
      if (e instanceof ApiError && e.code === 'cancelled') return;
      const err = toLoadError(e, '统计加载失败');
      statsError = err;
      if (err.forbidden) stats = null;
      if (!err.forbidden && stats) {
        ui.toast(err.detail, 'danger');
      }
    } finally {
      if (mySeq === statsSeq) loading = false;
    }
  }

  $effect(() => {
    void forum.fid;
    if (subTab === 'recycle') void loadRecycle(1);
    else if (subTab === 'blacklist') void loadBlacklist(1);
    else if (subTab === 'stats') void loadStats();
  });

  function toggleRecycleKey(key: string) {
    selectedKeys = selectedKeys.includes(key)
      ? selectedKeys.filter((k) => k !== key)
      : [...selectedKeys, key];
  }

  async function recoverSelected() {
    const chosen = recycleItems.filter((i) => selectedKeys.includes(itemKey(i)));
    if (!chosen.length || busy) return;
    const { ok } = await ui.ask({
      title: `恢复选中的 ${chosen.length} 条内容？`,
      body: '将从本吧回收站恢复到前台显示，执行后会逐项汇报成败结果。',
      okLabel: '确认恢复',
    });
    if (!ok) return;
    busy = true;
    try {
      const res = await api.recoverRecycleBin(forum.fid, {
        items: chosen.map((c) => ({ tid: c.tid, pid: c.pid || null })),
      });
      recoverResults = res.results;
      if (res.succeeded > 0) {
        swrCache.invalidateForum(forum.fid);
        onRecovered?.();
      }
      ui.toast(
        `恢复完成：成功 ${res.succeeded}${res.failed > 0 ? `，失败 ${res.failed}` : ''}`,
        res.failed > 0 ? 'info' : 'success',
      );
      await loadRecycle(recyclePage);
    } catch (e) {
      ui.toast(formatActionError('恢复失败', e), 'danger');
    } finally {
      busy = false;
    }
  }

  async function addBlacklist() {
    if (busy) return;
    const portrait = newPortrait.trim();
    const userId = Number(newUserId.trim()) || 0;
    if (!portrait && userId <= 0) {
      ui.toast('请填写用户的头像标识或数字编号', 'info');
      return;
    }
    busy = true;
    try {
      await api.addForumBlacklist(forum.fid, {
        target: portrait || String(userId),
        portrait: portrait || null,
        user_id: userId > 0 ? userId : null,
      });
      newPortrait = '';
      newUserId = '';
      ui.toast('已加入本吧黑名单', 'success');
      await loadBlacklist(1);
    } catch (e) {
      ui.toast(formatActionError('加入黑名单失败', e), 'danger');
    } finally {
      busy = false;
    }
  }

  async function removeBlacklist(entry: ForumBlacklistEntry) {
    if (busy) return;
    const { ok } = await ui.ask({
      title: `将「${entry.nick_name || entry.user_name || entry.portrait}」移出黑名单？`,
      body: '移出后该用户可恢复在本吧的正常互动权限。',
      okLabel: '移出',
      danger: true,
    });
    if (!ok) return;
    busy = true;
    try {
      await api.removeForumBlacklist(forum.fid, {
        target: entry.portrait || entry.user_name || String(entry.user_id),
        portrait: entry.portrait || null,
        user_id: entry.user_id > 0 ? entry.user_id : null,
      });
      blacklist = blacklist.filter((b) => b.portrait !== entry.portrait || b.user_id !== entry.user_id);
      swrCache.forget(`blacklist:${forum.fid}`);
      ui.toast('已移出黑名单', 'success');
    } catch (e) {
      ui.toast(formatActionError('移出黑名单失败', e), 'danger');
    } finally {
      busy = false;
    }
  }

  function toggleSyncTarget(fid: number) {
    syncTargetFids = syncTargetFids.includes(fid)
      ? syncTargetFids.filter((id) => id !== fid)
      : [...syncTargetFids, fid];
  }

  async function previewSync() {
    if (!syncTargetFids.length || busy) return;
    busy = true;
    try {
      syncPreview = await api.previewBlacklistSync({
        source_fid: forum.fid,
        target_fids: syncTargetFids,
      });
    } catch (e) {
      ui.toast(formatActionError('同步预览失败', e), 'danger');
    } finally {
      busy = false;
    }
  }

  async function executeSync() {
    if (!syncPreview || busy) return;
    const addCount = syncPreview.targets.reduce((n, t) => n + t.to_add.length, 0);
    const { ok } = await ui.ask({
      title: `确认跨吧同步黑名单？`,
      body: `将向 ${syncPreview.targets.length} 个管辖吧补齐 ${addCount} 条黑名单记录。`,
      okLabel: '确认同步',
    });
    if (!ok) return;
    busy = true;
    try {
      const results = await api.executeBlacklistSync({
        plan_id: syncPreview.plan_id,
      });
      const added = results.reduce((n, r) => n + r.added, 0);
      const failed = results.reduce((n, r) => n + r.failed, 0);
      ui.toast(
        `同步完成：新增 ${added} 条${failed > 0 ? `，失败 ${failed} 条` : ''}`,
        failed > 0 ? 'info' : 'success',
      );
      syncPreview = null;
      syncTargetFids = [];
    } catch (e) {
      ui.toast(formatActionError('黑名单同步失败', e), 'danger');
    } finally {
      busy = false;
    }
  }

  async function exportStats(format: 'csv' | 'json') {
    if (busy) return;
    busy = true;
    try {
      const file = await api.exportBawuStats(forum.fid, format, statsPages);
      const blob = new Blob([file.text], { type: file.contentType });
      const filename = file.filename || `${forum.fname}-bawu-stats.${format}`;
      const location = await saveBlob(filename, blob, file.contentType);
      const label = format === 'csv' ? '统计表格' : '统计数据文件';
      ui.toast(location ? `已导出${label}到${location}` : `已导出${label}`, 'success');
    } catch (e) {
      ui.toast(formatActionError('导出失败', e), 'danger');
    } finally {
      busy = false;
    }
  }
</script>

<div class="flex flex-col gap-4">
  <div class="flex flex-wrap items-center justify-between gap-2">
    <Segmented
      bind:value={subTab}
      label="更多管理"
      options={[
        { value: 'recycle', label: '回收站' },
        { value: 'blacklist', label: '本吧黑名单' },
        { value: 'stats', label: '工作量统计' },
        { value: 'maintenance', label: '维护计划' },
      ]}
    />
  </div>

  {#if subTab === 'maintenance'}
    <LazyView loader={loadThreadBumpListPane} props={{ fid: forum.fid }} />
  {:else if loading}
    <State compact loading text="正在加载…" />
  {:else if subTab === 'recycle'}
    {#if !recycleError?.forbidden}
      <div class="flex flex-wrap items-center justify-end gap-2">
        <button
          type="button"
          class="btn btn-primary h-8 gap-1 px-3 text-xs"
          disabled={!selectedKeys.length || busy}
          onclick={() => void recoverSelected()}
        >
          <RotateCcw size={13} />批量恢复 ({selectedKeys.length})
        </button>
      </div>
    {/if}

    {#if recoverResults.length}
      <div class="rounded-lg border border-line bg-bg/60 p-3 text-xs">
        <div class="mb-1 flex flex-wrap items-center justify-between font-medium text-ink">
          <span>上次恢复结果</span>
          <button type="button" class="text-ink-3 hover:text-ink" onclick={() => (recoverResults = [])}>收起</button>
        </div>
        <ul class="flex flex-col gap-1 text-ink-2">
          {#each recoverResults as r, __i (uniqueKey(`${r.tid}:${r.pid}`, __i))}
            <li class="flex items-center justify-between gap-2">
              <span class="truncate">帖 {r.tid}{r.pid ? ` / 回复 ${r.pid}` : ''}</span>
              <Badge tone={r.ok ? 'success' : 'danger'}>{r.ok ? '已恢复' : r.message || '失败'}</Badge>
            </li>
          {/each}
        </ul>
      </div>
    {/if}

    {#if recycleItems.length}
      <ul class="card divide-y divide-line">
        {#each recycleItems as item, __i (uniqueKey(itemKey(item), __i))}
          <li class="flex items-start gap-3 px-3.5 py-3 text-sm">
            <input
              type="checkbox"
              class="mt-1"
              checked={selectedKeys.includes(itemKey(item))}
              onchange={() => toggleRecycleKey(itemKey(item))}
            />
            <div class="min-w-0 flex-1">
              <div class="flex flex-wrap items-center gap-2">
                <Badge tone="neutral">{item.is_thread ? '主题帖' : '回复'}</Badge>
                <span class="font-medium text-ink">{item.title || '（无标题）'}</span>
              </div>
              {#if item.content}
                <p class="mt-1 line-clamp-2 text-xs text-ink-2">{item.content}</p>
              {/if}
              <p class="mt-1 text-xs text-ink-3">
                作者：{item.author_name || '未知'} · 操作人：{item.operator || '系统'}{#if item.deleted_at} · {timeAgo(item.deleted_at)}{/if}
              </p>
            </div>
          </li>
        {/each}
      </ul>
      <div class="flex items-center justify-end gap-2">
        <button type="button" class="btn h-8 text-xs" disabled={recyclePage <= 1} onclick={() => void loadRecycle(recyclePage - 1)}>上一页</button>
        <span class="text-xs tabular-nums text-ink-3">第 {recyclePage} 页</span>
        <button type="button" class="btn h-8 text-xs" disabled={!recycleMore} onclick={() => void loadRecycle(recyclePage + 1)}>下一页</button>
      </div>
    {:else if recycleError}
      <div class="rounded-xl border border-line bg-panel">
        <State
          compact
          icon={recycleError.forbidden ? ShieldAlert : undefined}
          title={recycleError.title}
          text={recycleError.detail}
          retry={recycleError.forbidden ? undefined : () => void loadRecycle(recyclePage)}
        />
      </div>
    {:else}
      <p class="rounded-lg border border-dashed border-line py-10 text-center text-xs text-ink-3">回收站为空</p>
    {/if}
  {:else if subTab === 'blacklist'}
    <div class="card flex flex-wrap items-end gap-2 p-3">
      <label class="flex min-w-40 flex-1 flex-col gap-1 text-xs text-ink-3">
        头像标识
        <input class="field h-8 text-xs" placeholder="tb.1.xxxx.yyyy" disabled={Boolean(blacklistError?.forbidden)} bind:value={newPortrait} />
      </label>
      <label class="flex w-36 flex-col gap-1 text-xs text-ink-3">
        数字编号（可选）
        <input class="field h-8 text-xs tabular-nums" placeholder="用户编号" disabled={Boolean(blacklistError?.forbidden)} bind:value={newUserId} />
      </label>
      <button type="button" class="btn btn-primary h-8 text-xs" disabled={busy || Boolean(blacklistError?.forbidden)} onclick={() => void addBlacklist()}>
        加入黑名单
      </button>
    </div>
    {#if blacklistError?.forbidden}
      <p class="rounded-lg border border-warn/30 bg-warn-soft/50 px-3 py-2 text-xs text-warn-text" role="alert">
        当前账号缺少该贴吧黑名单管理权限（403），已禁用添加操作。请切换有权限的大吧主账号后重试。
      </p>
    {/if}

    {#if otherManagedForums.length}
      <div class="rounded-lg border border-line bg-bg/50 p-3 text-xs">
        <div class="mb-2 flex flex-wrap items-center justify-between gap-2">
          <span class="font-medium text-ink">跨吧同步黑名单（先预览差异再确认）</span>
          <button type="button" class="btn h-7 text-xs" disabled={!syncTargetFids.length || busy} onclick={() => void previewSync()}>
            预览同步差异
          </button>
        </div>
        <div class="flex flex-wrap gap-2">
          {#each otherManagedForums as target, __i (uniqueKey(target.fid, __i))}
            <label class="flex items-center gap-1.5 rounded-full border border-line bg-panel px-2.5 py-1 text-ink-2">
              <input
                type="checkbox"
                checked={syncTargetFids.includes(target.fid)}
                onchange={() => toggleSyncTarget(target.fid)}
              />
              {forumTitle(target.fname)}
            </label>
          {/each}
        </div>
        {#if syncPreview}
          <div class="mt-3 flex flex-col gap-2 border-t border-line pt-2.5">
            {#each syncPreview.targets as diff, __i (uniqueKey(diff.target_fid, __i))}
              <div class="flex flex-wrap items-center justify-between gap-2 text-ink-2">
                <span class="max-w-full truncate">{forumTitle(diff.target_fname)}</span>
                <span class="tabular-nums">新增 {diff.to_add.length} 条 · 已存在 {diff.skipped_existing} 条</span>
              </div>
            {/each}
            <div class="flex justify-end gap-2">
              <button type="button" class="btn btn-quiet h-7 text-xs" onclick={() => (syncPreview = null)}>取消</button>
              <button type="button" class="btn btn-primary h-7 text-xs" disabled={busy} onclick={() => void executeSync()}>
                确认执行同步
              </button>
            </div>
          </div>
        {/if}
      </div>
    {/if}

    {#if blacklist.length}
      <ul class="card divide-y divide-line">
        {#each blacklist as entry, __i (uniqueKey(`${entry.portrait}:${entry.user_id}`, __i))}
          <li class="flex items-center justify-between gap-3 px-3.5 py-2.5 text-sm">
            <div class="min-w-0 flex-1">
              <div class="truncate font-medium text-ink">{entry.nick_name || entry.user_name || entry.portrait}</div>
              <p class="truncate text-xs text-ink-3">{entry.portrait || `编号 ${entry.user_id}`}</p>
            </div>
            <button
              type="button"
              class="btn btn-quiet h-7 gap-1 px-2 text-xs text-danger-text"
              disabled={busy}
              onclick={() => void removeBlacklist(entry)}
            >
              <Trash2 size={13} />移出
            </button>
          </li>
        {/each}
      </ul>
      <div class="flex items-center justify-end gap-2">
        <button type="button" class="btn h-8 text-xs" disabled={blacklistPage <= 1} onclick={() => void loadBlacklist(blacklistPage - 1)}>上一页</button>
        <span class="text-xs tabular-nums text-ink-3">第 {blacklistPage} 页</span>
        <button type="button" class="btn h-8 text-xs" disabled={!blacklistMore} onclick={() => void loadBlacklist(blacklistPage + 1)}>下一页</button>
      </div>
    {:else if blacklistError}
      <div class="rounded-xl border border-line bg-panel">
        <State
          compact
          icon={blacklistError.forbidden ? ShieldAlert : undefined}
          title={blacklistError.title}
          text={blacklistError.detail}
          retry={blacklistError.forbidden ? undefined : () => void loadBlacklist(blacklistPage)}
        />
      </div>
    {:else}
      <p class="rounded-lg border border-dashed border-line py-10 text-center text-xs text-ink-3">本吧黑名单暂无记录</p>
    {/if}
  {:else}
    <div class="flex flex-wrap items-center justify-between gap-2">
      <label class="flex items-center gap-2 text-xs text-ink-3">
        采样日志页数
        <Select
          class="h-8 w-28 text-xs"
          title="采样日志页数"
          bind:value={statsPages}
          options={[{ value: 1, label: '近 1 页' }, { value: 2, label: '近 2 页' }, { value: 5, label: '近 5 页' }, { value: 10, label: '近 10 页' }]}
          onchange={() => void loadStats()}
        />
      </label>
      <div class="flex items-center gap-2">
        <button type="button" class="btn h-8 gap-1 px-2.5 text-xs" disabled={busy} onclick={() => void exportStats('csv')}>
          <Download size={13} />导出表格
        </button>
        <button type="button" class="btn h-8 gap-1 px-2.5 text-xs" disabled={busy} onclick={() => void exportStats('json')}>
          <Download size={13} />导出数据文件
        </button>
      </div>
    </div>

    {#if stats}
      <div class="grid grid-cols-2 gap-2 text-xs sm:grid-cols-3">
        <div class="rounded-lg border border-line bg-bg/60 p-3">
          <div class="text-ink-3">帖子操作记录</div>
          <div class="mt-1 text-lg font-semibold tabular-nums text-ink">{stats.total_post_logs}</div>
        </div>
        <div class="rounded-lg border border-line bg-bg/60 p-3">
          <div class="text-ink-3">用户操作记录</div>
          <div class="mt-1 text-lg font-semibold tabular-nums text-ink">{stats.total_user_logs}</div>
        </div>
        <div class="rounded-lg border border-line bg-bg/60 p-3">
          <div class="text-ink-3">活跃吧务人数</div>
          <div class="mt-1 text-lg font-semibold tabular-nums text-ink">{stats.operators.length}</div>
        </div>
      </div>

      {#if stats.operators.length}
        <div class="card overflow-x-auto">
          <table class="w-full min-w-[540px] text-left text-xs">
            <thead class="border-b border-line bg-bg/60 text-ink-3">
              <tr>
                <th class="px-3 py-2 font-medium whitespace-nowrap">吧务员</th>
                <th class="px-3 py-2 text-right font-medium whitespace-nowrap">删帖</th>
                <th class="px-3 py-2 text-right font-medium whitespace-nowrap">封禁</th>
                <th class="px-3 py-2 text-right font-medium whitespace-nowrap">恢复</th>
                <th class="px-3 py-2 text-right font-medium whitespace-nowrap">加精/置顶</th>
                <th class="px-3 py-2 text-right font-medium whitespace-nowrap">其他</th>
                <th class="px-3 py-2 text-right font-medium whitespace-nowrap">合计</th>
              </tr>
            </thead>
            <tbody class="divide-y divide-line tabular-nums text-ink">
              {#each stats.operators as op, __i (uniqueKey(op.operator, __i))}
                <tr>
                  <td class="px-3 py-2 font-medium whitespace-nowrap">{op.operator}</td>
                  <td class="px-3 py-2 text-right whitespace-nowrap">{op.post_deletes}</td>
                  <td class="px-3 py-2 text-right whitespace-nowrap">{op.user_bans}</td>
                  <td class="px-3 py-2 text-right whitespace-nowrap">{op.recovers}</td>
                  <td class="px-3 py-2 text-right whitespace-nowrap">{op.goods_and_tops}</td>
                  <td class="px-3 py-2 text-right whitespace-nowrap">{op.other_actions}</td>
                  <td class="px-3 py-2 text-right font-semibold whitespace-nowrap">{op.total_actions}</td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      {:else}
        <p class="py-8 text-center text-xs text-ink-3">采样范围内暂无吧务操作记录</p>
      {/if}
    {:else if statsError}
      <div class="rounded-xl border border-line bg-panel">
        <State
          compact
          icon={statsError.forbidden ? ShieldAlert : undefined}
          title={statsError.title}
          text={statsError.detail}
          retry={statsError.forbidden ? undefined : () => void loadStats()}
        />
      </div>
    {/if}
  {/if}
</div>
