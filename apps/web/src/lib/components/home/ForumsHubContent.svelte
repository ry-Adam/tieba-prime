<script lang="ts">
  import { onDestroy, untrack } from 'svelte';
  import { uniqueKey } from '$lib/utils/dedupe';
  import Check from 'lucide-svelte/icons/check';
  import CheckCheck from 'lucide-svelte/icons/check-check';
  import LogIn from 'lucide-svelte/icons/log-in';
  import Plus from 'lucide-svelte/icons/plus';
  import Search from 'lucide-svelte/icons/search';
  import ShieldCheck from 'lucide-svelte/icons/shield-check';
  import { api, errorText } from '$lib/api';
  import LazyView from '$lib/components/shell/LazyView.svelte';
  import Avatar from '$lib/components/ui/Avatar.svelte';
  import { data } from '$lib/stores/data.svelte';
  import { progress } from '$lib/stores/progress.svelte';
  import { swrCache } from '$lib/stores/swr-cache';
  import { ui } from '$lib/stores/ui.svelte';
  import { workspace } from '$lib/stores/workspace.svelte';
  import type { Forum } from '$lib/types';
  import { forumTitle, levelTier } from '$lib/utils/format';
  import { prefetchOnIntent } from '$lib/utils/prefetch';
  import { createSignDoneBannerController, getBeijingDateKey } from './sign-done-banner';

  const loadSignDetail = () => import('$lib/components/sign/SignDetailModal.svelte');

  let { compact = false }: { compact?: boolean } = $props();

  let forumsExpanded = $state(false);
  let signBusy = $state(false);
  let signElapsedMs = $state<number | null>(null);
  let signModalOpen = $state(false);
  let rootEl = $state<HTMLDivElement | null>(null);
  let signDoneRevision = $state(0);
  let signDoneDateKey = $state(getBeijingDateKey());
  const signDoneController = createSignDoneBannerController({
    onVisibilityChange: () => {
      signDoneRevision += 1;
    },
  });

  const account = $derived(data.defaultAccount);
  const allForums = $derived(data.forums.value);
  const signSnap = $derived(data.signForums);

  const SIGN_FORUMS_FRESH_MS = 45_000;
  let signRequestedFor: string | null = null;
  $effect(() => {
    const accId = account?.id ?? null;
    const todayCst = signDoneDateKey;
    if (!accId) {
      signRequestedFor = null;
      return;
    }
    const requestKey = `${accId}:${todayCst}`;
    untrack(() => {
      if (signRequestedFor === requestKey) return;
      signRequestedFor = requestKey;
      const dateRolled =
        progress.ensureSignDateCurrent(todayCst) || data.ensureSignForumsDateCurrent();
      // 超过新鲜度窗口或跨北京自然日时必须核对：昨天的「已签」绝不留到今天，当日切回也不重复请求
      if (
        !data.signForumsLoading &&
        !data.signForumsRefreshing &&
        (dateRolled || !swrCache.isFreshSignForums(SIGN_FORUMS_FRESH_MS))
      ) {
        void data.loadSignForums(dateRolled);
      }
      if (
        !progress.signLoading &&
        (dateRolled || !progress.signSummary || progress.signSummary.dateCst !== todayCst)
      ) {
        void progress.loadSignStatus();
      }
      // 必须严格按北京时间今日日期拉取签到日志，防止把昨日历史日志误合并为今日已签
      void api.sign
        .logs({ account_id: accId, date: todayCst, limit: 500 })
        .then((logs) => {
          if (signRequestedFor !== requestKey) return;
          const todayLogs = logs.filter((l) => l.sign_date_cst === todayCst);
          progress.reconcileSignSnapshot(
            todayLogs.map((l) => ({
              fid: Number(l.fid),
              status: l.status,
              sign_date_cst: l.sign_date_cst,
            })),
            { dateCst: todayCst, replace: true },
          );
        })
        .catch(() => {
          // 静默忽略初始签到记录拉取失败
        });
    });
  });

  // 切回前台或跨北京时间零点时同步刷新日期键，触发新自然日全量对账
  $effect(() => {
    if (typeof document === 'undefined') return;
    const syncDateOnResume = () => {
      if (document.visibilityState !== 'visible') return;
      const today = getBeijingDateKey();
      if (today !== signDoneDateKey) {
        signDoneDateKey = today;
        progress.ensureSignDateCurrent(today);
        data.ensureSignForumsDateCurrent();
      }
    };
    document.addEventListener('visibilitychange', syncDateOnResume);
    return () => document.removeEventListener('visibilitychange', syncDateOnResume);
  });

  /** 实时合并今日已签集合：当日快照 + 当日实时进度状态表 */
  const effectiveSignedFids = $derived.by(() => {
    // eslint-disable-next-line svelte/prefer-svelte-reactivity -- read-only Set built inside $derived.by
    const s = new Set<number>();
    if (signSnap && signSnap.forums.length > 0) {
      for (const sf of signSnap.forums) {
        if (sf.is_sign_in) s.add(Number(sf.fid));
      }
    }
    if (progress.signDateCst === signDoneDateKey) {
      for (const [fidStr, st] of Object.entries(progress.signForumStatuses)) {
        if (st === 'success' || st === 'already_signed') {
          const fid = Number(fidStr);
          if (fid > 0) s.add(fid);
        }
      }
    }
    return s;
  });

  interface GridForum {
    fid: number;
    fname: string;
    avatar_url: string;
    user_level: number;
    is_sign_in: boolean;
    is_bawu: boolean;
    patrol_enabled: boolean;
  }

  /** 合并上游全量关注吧与本地已添加吧，默认按等级降序排列 */
  const gridForums = $derived.by<GridForum[]>(() => {
    // eslint-disable-next-line svelte/prefer-svelte-reactivity -- local lookup Map inside $derived.by
    const byId = new Map<number, Forum>();
    for (const f of allForums) byId.set(f.fid, f);
    const merged: GridForum[] = [];
    // eslint-disable-next-line svelte/prefer-svelte-reactivity -- local dedupe Set inside $derived.by
    const seen = new Set<number>();

    if (signSnap && signSnap.forums.length > 0) {
      for (const sf of signSnap.forums) {
        seen.add(sf.fid);
        const local = byId.get(sf.fid);
        merged.push({
          fid: sf.fid,
          fname: sf.fname,
          avatar_url: sf.avatar || local?.avatar_url || '',
          user_level: sf.user_level || 0,
          is_sign_in: sf.is_sign_in || effectiveSignedFids.has(Number(sf.fid)),
          is_bawu: (local?.bawu_role ?? 'none') !== 'none',
          patrol_enabled: local?.patrol_enabled ?? false,
        });
      }
    }

    for (const f of allForums) {
      if (seen.has(f.fid)) continue;
      merged.push({
        fid: f.fid,
        fname: f.fname,
        avatar_url: f.avatar_url,
        user_level: 0,
        is_sign_in: effectiveSignedFids.has(f.fid),
        is_bawu: f.bawu_role !== 'none',
        patrol_enabled: f.patrol_enabled,
      });
    }

    merged.sort((a, b) => {
      if (b.user_level !== a.user_level) return b.user_level - a.user_level;
      if (a.is_sign_in !== b.is_sign_in) return a.is_sign_in ? -1 : 1;
      return a.fname.localeCompare(b.fname, 'zh-CN');
    });
    return merged;
  });

  const initialCount = $derived(compact ? 30 : 40);
  const visibleForums = $derived(
    forumsExpanded || gridForums.length <= initialCount ? gridForums : gridForums.slice(0, initialCount),
  );

  /** 官方 App 顶部「最近逛的吧」横向大方标条：优先真实浏览足迹，首开无足迹时自动补齐常逛贴吧 */
  const recentStripForums = $derived.by(() => {
    const out: Array<{ fid: number; fname: string; avatar: string; level: number; is_sign_in: boolean }> = [];
    // eslint-disable-next-line svelte/prefer-svelte-reactivity -- local dedupe Set inside $derived.by
    const seen = new Set<number>();
    const byFid = new Map(gridForums.map((f) => [f.fid, f]));
    for (const rf of data.recentForums) {
      if (seen.has(rf.fid)) continue;
      seen.add(rf.fid);
      const matched = byFid.get(rf.fid);
      out.push({
        fid: rf.fid,
        fname: rf.fname,
        avatar: rf.avatar || matched?.avatar_url || '',
        level: matched?.user_level ?? rf.level ?? 0,
        is_sign_in: matched?.is_sign_in ?? false,
      });
      if (out.length >= 10) break;
    }
    if (out.length < 8) {
      for (const f of gridForums) {
        if (seen.has(f.fid)) continue;
        seen.add(f.fid);
        out.push({
          fid: f.fid,
          fname: f.fname,
          avatar: f.avatar_url ?? '',
          level: f.user_level,
          is_sign_in: f.is_sign_in,
        });
        if (out.length >= 8) break;
      }
    }
    return out;
  });

  const accountSignStatus = $derived(
    account
      ? (progress.signStatuses.find(
          (s) => s.account_id === account.id && s.sign_date_cst === signDoneDateKey,
        ) ?? null)
      : null,
  );
  const signCountKnown = $derived(
    (signSnap !== null && signSnap.forums.length > 0) ||
      accountSignStatus !== null ||
      (progress.signSummary !== null && progress.signSummary.dateCst === signDoneDateKey) ||
      effectiveSignedFids.size > 0,
  );
  const totalSignForums = $derived(
    signSnap && signSnap.forums.length > 0
      ? signSnap.forums.length
      : (accountSignStatus?.total_forums ??
          (progress.signSummary?.dateCst === signDoneDateKey ? progress.signSummary.total : null) ??
          gridForums.length),
  );
  const signLive = $derived(
    progress.signProgress &&
      progress.signProgress.sign_date_cst === signDoneDateKey &&
      (!account || progress.signProgress.account_id === account.id)
      ? progress.signProgress
      : null,
  );
  const signedCount = $derived.by(() => {
    const merged = effectiveSignedFids.size;
    const summarySigned = accountSignStatus
      ? accountSignStatus.signed_count + accountSignStatus.already_signed_count
      : progress.signSummary?.dateCst === signDoneDateKey
        ? progress.signSummary.signed
        : 0;
    const liveSigned = signLive ? signLive.signed + signLive.already_signed : 0;
    const best = Math.max(merged, summarySigned, liveSigned);
    return totalSignForums > 0 ? Math.min(totalSignForums, best) : best;
  });
  const signProgressDone = $derived.by(() => {
    const liveDone = signLive?.done ?? 0;
    const best = Math.max(effectiveSignedFids.size, signedCount, liveDone);
    return totalSignForums > 0 ? Math.min(totalSignForums, best) : best;
  });
  const signPercent = $derived(
    totalSignForums > 0 ? Math.min(100, Math.round((signProgressDone / totalSignForums) * 100)) : 0,
  );
  const failedSignCount = $derived.by(() => {
    let mapFailed = 0;
    if (progress.signDateCst === signDoneDateKey) {
      for (const [fidStr, st] of Object.entries(progress.signForumStatuses)) {
        if (st === 'failed' || st === 'risk_control' || st === 'auth_expired') {
          const fid = Number(fidStr);
          if (fid > 0 && !effectiveSignedFids.has(fid)) {
            mapFailed += 1;
          }
        }
      }
    }
    const statusFailed = accountSignStatus?.failed_count ?? 0;
    const liveFailed = signLive ? signLive.failed : 0;
    return Math.max(mapFailed, statusFailed, liveFailed);
  });
  const isSigning = $derived(signBusy || progress.signRunning);
  const signDoneAll = $derived(
    signCountKnown && totalSignForums > 0 && signedCount >= totalSignForums && failedSignCount === 0,
  );
  const signAccountKey = $derived(account?.id ?? '');
  const signBannerState = $derived({
    total: totalSignForums,
    signed: signedCount,
    failed: failedSignCount,
    signing: isSigning,
    signCountKnown,
  });
  const hasBaseProgressBar = $derived(
    isSigning ||
      Boolean(signLive) ||
      signElapsedMs !== null ||
      failedSignCount > 0 ||
      (totalSignForums > 0 && signedCount > 0),
  );
  const paneVisible = $derived.by(() => {
    const leftId = workspace.left;
    const rightId = workspace.right;
    const homeTab = workspace.homeTab;
    const tabs = workspace.tabs;
    const el = rootEl;
    if (!el) return false;
    const hostMain = el.closest('main[data-testid]');
    const testId = hostMain?.getAttribute('data-testid');
    if (testId === 'view-home') {
      return (leftId === 'home' || rightId === 'home') && homeTab === 'forums';
    }
    if (testId) {
      return tabs.some(
        (t) => t.kind === 'page' && t.page === 'forums' && (t.id === leftId || t.id === rightId),
      );
    }
    return true;
  });
  const showSignProgressBar = $derived.by(() => {
    void signDoneRevision;
    if (!account) return false;
    return signDoneController.shouldShow(
      signAccountKey,
      signDoneDateKey,
      signBannerState,
      hasBaseProgressBar,
    );
  });

  $effect(() => {
    const accKey = signAccountKey;
    const state = signBannerState;
    const visible = paneVisible;
    untrack(() => {
      const result = signDoneController.sync({
        accountKey: accKey,
        state,
        paneVisible: visible,
      });
      if (result.dateKey !== signDoneDateKey) {
        signDoneDateKey = result.dateKey;
      }
      signDoneRevision += 1;
    });
  });

  onDestroy(() => {
    signDoneController.dispose();
  });

  // 签到运行期间的 2.5 秒兜底对账轮询，防止切后台或网络抖动后进度停住
  $effect(() => {
    const accId = account?.id ?? null;
    if (!accId || !isSigning) return;
    let cancelled = false;
    const poll = async () => {
      if (cancelled) return;
      try {
        const todayCst = getBeijingDateKey();
        if (todayCst !== signDoneDateKey) {
          signDoneDateKey = todayCst;
        }
        const [statuses, logs] = await Promise.all([
          api.sign.status({ account_id: accId }),
          api.sign.logs({ account_id: accId, date: todayCst, limit: 500 }),
        ]);
        if (cancelled) return;
        const effectiveDate = statuses[0]?.sign_date_cst || todayCst;
        progress.ensureSignDateCurrent(effectiveDate);
        progress.signStatuses = statuses;
        const accStatus =
          statuses.find((s) => s.account_id === accId && s.sign_date_cst === effectiveDate) ??
          statuses[0];
        const total = accStatus?.total_forums ?? totalSignForums;
        const completed = accStatus
          ? accStatus.signed_count + accStatus.already_signed_count + accStatus.failed_count
          : 0;
        const allDone =
          (accStatus !== undefined &&
            total > 0 &&
            accStatus.pending_count === 0 &&
            completed >= total) ||
          Boolean(accStatus?.stopped_reason);
        const todayLogs = logs.filter((l) => l.sign_date_cst === effectiveDate);
        progress.reconcileSignSnapshot(
          todayLogs.map((l) => ({
            fid: Number(l.fid),
            status: l.status,
            sign_date_cst: l.sign_date_cst,
          })),
          { total, done: allDone, dateCst: effectiveDate, replace: true },
        );
        if (allDone) {
          signBusy = false;
          void data.loadSignForums(true);
        }
      } catch {
        // 静默忽略单次轮询失败，等待下一拍或主请求结束
      }
    };
    const timer = setInterval(() => void poll(), 2500);
    return () => {
      cancelled = true;
      clearInterval(timer);
    };
  });

  function openForumItem(item: { fid: number; fname: string; avatar?: string; level?: number; isSigned?: boolean }) {
    swrCache.seedForumPreview({
      fid: item.fid,
      fname: item.fname,
      avatar_url: item.avatar ?? '',
      level_id: item.level ?? 0,
      is_sign_in: item.isSigned,
    });
    data.seedForum({
      fid: item.fid,
      fname: item.fname,
      avatar_url: item.avatar ?? '',
    });
    data.recordForumVisit({
      fid: item.fid,
      fname: item.fname,
      avatar: item.avatar ?? '',
      level: item.level ?? 0,
    });
    workspace.openForum(item.fid, item.fname);
  }

  async function runQuickSign() {
    if (isSigning) return;
    signBusy = true;
    progress.setSignRunning(true);
    signElapsedMs = null;
    const t0 = performance.now();
    try {
      const results = await api.sign.all({ account_id: account?.id ?? null, force_retry_failed: false });
      signElapsedMs = Math.round(performance.now() - t0);
      const entries = results.flatMap((r) => r.entries ?? []);
      const total = results.reduce((n, r) => n + (r.total ?? 0), 0);
      const failed = results.reduce((n, r) => n + (r.failed ?? 0), 0);
      const stopped = results.find((r) => r.stopped_reason)?.stopped_reason ?? null;
      progress.reconcileSignSnapshot(
        entries.map((e) => ({ fid: Number(e.fid), status: e.status })),
        { total, done: true },
      );
      for (const e of entries) {
        if (e.status === 'success' || e.status === 'already_signed') {
          data.markForumSigned(Number(e.fid));
        }
      }
      await Promise.allSettled([data.loadSignForums(true), progress.loadSignStatus()]);
      if (stopped) {
        ui.toast(stopped, 'info');
      } else if (failed > 0) {
        ui.toast(`签到完成：${failed} 个贴吧未成功，点击明细可查看或补签`, 'info');
      } else {
        ui.toast('今日已全部签到', 'success');
      }
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      signBusy = false;
      progress.setSignRunning(false);
    }
  }
</script>

<div bind:this={rootEl} class="w-full min-w-0 max-w-full space-y-2.5 overflow-x-hidden max-md:space-y-2">
  {#if !account && allForums.length === 0}
    <div
      class="card mx-auto my-8 flex max-w-[460px] flex-col items-center px-7 py-10 text-center max-md:mx-3"
      data-testid="home-onboarding-card"
    >
      <h2 class="text-lg font-semibold text-ink">登录后查看你关注的贴吧</h2>
      <p class="mt-2 max-w-[340px] text-sm leading-relaxed text-balance text-ink-2">
        登录后自动同步全部关注吧、贴吧等级与一键批量签到，也可以直接搜索任意贴吧逛贴。
      </p>
      <div class="mt-6 flex flex-wrap justify-center gap-2.5">
        <button
          type="button"
          class="btn btn-primary"
          data-testid="home-login-btn"
          onclick={() => ui.openLogin()}
        >
          <LogIn size={15} />立即登录
        </button>
        <button type="button" class="btn" onclick={() => (ui.paletteOpen = true)}>
          <Search size={15} />搜索贴吧
        </button>
      </div>
    </div>
  {:else}
    <!-- 最近逛的吧（官方 App 顶部横向大方标条） -->
    {#if recentStripForums.length > 0}
      <section
        class="w-full min-w-0 max-w-full overflow-hidden rounded-2xl border border-line bg-panel px-3.5 py-3 shadow-[0_1px_2px_rgb(20_32_56/0.03)] max-md:rounded-none max-md:border-x-0 max-md:border-t-0 max-md:px-3 max-md:py-2.5 max-md:shadow-none"
        aria-label="最近逛的吧"
        data-testid="home-recent-forums"
      >
        <div class="mb-2 flex items-center justify-between gap-2 px-0.5">
          <h2 class="text-[13.5px] font-semibold tracking-tight text-ink">最近逛的吧</h2>
          <span class="shrink-0 text-[11px] font-medium text-ink-3 tabular-nums">
            {data.recentForums.length >= recentStripForums.length ? `${data.recentForums.length} 个足迹` : '足迹与常逛'}
          </span>
        </div>
        <div class="scroll-x no-bar flex w-full min-w-0 max-w-full gap-2 overflow-x-auto pb-1">
          {#each recentStripForums as rf, __i (uniqueKey(rf.fid, __i))}
            <button
              type="button"
              class="group flex w-[84px] shrink-0 flex-col items-center gap-1.5 rounded-xl px-1.5 py-1.5 text-center transition-colors hover:bg-hover active:bg-hover"
              title={forumTitle(rf.fname)}
              {@attach prefetchOnIntent(() => swrCache.prefetchForum(rf.fid))}
              onclick={() => openForumItem({ fid: rf.fid, fname: rf.fname, avatar: rf.avatar, level: rf.level, isSigned: rf.is_sign_in })}
            >
              <div class="relative">
                <Avatar src={rf.avatar} name={rf.fname} seed={String(rf.fid)} size={42} square />
                {#if rf.is_sign_in}
                  <span
                    class="absolute -right-0.5 -bottom-0.5 inline-flex size-3.5 items-center justify-center rounded-full bg-ok-text text-panel ring-2 ring-panel"
                    aria-label="已签"
                  >
                    <Check size={9} />
                  </span>
                {/if}
              </div>
              <span class="line-clamp-2 w-full text-[11.5px] leading-tight font-medium text-ink-2 group-hover:text-ink">
                {rf.fname}
              </span>
            </button>
          {/each}
        </div>
      </section>
    {/if}

    <!-- 吧务待办提示（仅在吧务模式且有待办时显示一条） -->
    <!-- 我关注的贴吧 -->
    <section
      class="rounded-2xl border border-line bg-panel p-3.5 max-md:rounded-none max-md:border-x-0 max-md:px-2.5 max-md:py-2.5"
      aria-label="我关注的贴吧"
      data-testid="home-frequent-forums"
    >
      <div class="flex flex-wrap items-center justify-between gap-1.5 pb-2">
        <div class="flex min-w-0 items-center gap-1.5">
          <h2 class="text-[14px] font-semibold text-ink">我关注的贴吧</h2>
          {#if gridForums.length > 0}
            <span class="rounded-full bg-sunken px-1.5 py-0.5 text-[11px] font-medium text-ink-3 tabular-nums">
              {gridForums.length}
            </span>
          {/if}
        </div>
        <div class="flex shrink-0 items-center gap-1">
          {#if account && totalSignForums > 0}
            {#if signDoneAll && !isSigning}
              <button
                type="button"
                class="btn h-7 gap-1 rounded-full border-ok/40 bg-ok-soft px-2.5 text-xs font-medium text-ok-text hover:opacity-90 max-md:min-h-9 pointer-coarse:min-h-9"
                data-testid="home-sign-done"
                onclick={() => (signModalOpen = true)}
              >
                <CheckCheck size={13} />
                <span class="tabular-nums">已签 {signedCount}/{totalSignForums}</span>
              </button>
            {:else}
              <button
                type="button"
                class="btn btn-primary h-7 gap-1 rounded-full px-2.5 text-xs max-md:min-h-9 pointer-coarse:min-h-9"
                data-testid="home-sign-btn"
                disabled={isSigning}
                onclick={() => void runQuickSign()}
              >
                <CheckCheck size={13} />
                <span>{isSigning ? '签到中…' : '一键签到'}</span>
                {#if !isSigning && signCountKnown && totalSignForums > 0}
                  <span class="opacity-80 tabular-nums">{signedCount}/{totalSignForums}</span>
                {/if}
              </button>
            {/if}
          {/if}
          <button
            type="button"
            class="btn btn-quiet h-7 gap-1 rounded-full px-2 text-xs text-ink-2 hover:text-ink max-md:min-h-9 pointer-coarse:min-h-9"
            onclick={() => {
              data.prepareForumSearch();
              workspace.openPage('search');
            }}
          >
            <Plus size={13} />添加贴吧
          </button>
        </div>
      </div>

      <!-- 实时签到进度条 -->
      {#if showSignProgressBar}
        <button
          type="button"
          class="mb-2.5 block w-full rounded-xl border px-3 py-2 text-left transition-colors {signDoneAll && !isSigning ? 'border-ok/25 bg-ok-soft/55 hover:bg-ok-soft/85' : 'border-line/70 bg-sunken/65 hover:bg-sunken'}"
          onclick={() => (signModalOpen = true)}
        >
          <div class="flex items-center justify-between gap-2 text-xs">
            <span
              class="min-w-0 truncate font-medium tabular-nums {signDoneAll && !isSigning ? 'text-ok-text' : 'text-ink-2'}"
              data-testid="home-sign-progress-text"
            >
              {#if isSigning}
                正在批量签到（{signProgressDone} / {totalSignForums}）…
              {:else if signDoneAll}
                今日已全部签到
              {:else if totalSignForums > 0}
                今日已签 {signedCount} / {totalSignForums} 吧
              {:else}
                查看签到详情
              {/if}
            </span>
            <span class="shrink-0 text-[11px] font-medium tabular-nums {signDoneAll && !isSigning ? 'text-ok-text' : 'text-ink-3'}">
              {#if signElapsedMs !== null && !isSigning}
                用时 {(signElapsedMs / 1000).toFixed(1)}s
              {:else}
                {signPercent}%
              {/if}
            </span>
          </div>
          <div class="mt-1.5 h-1.5 overflow-hidden rounded-full bg-panel/90 ring-1 ring-line/40 ring-inset">
            <div
              class="h-full rounded-full transition-all duration-300 {signDoneAll && !isSigning ? 'bg-ok-text' : 'bg-accent'}"
              style="width: {signPercent}%"
            ></div>
          </div>
        </button>
      {/if}

      {#if !data.forums.loaded && data.forums.loading && gridForums.length === 0}
        <div class="grid grid-cols-2 gap-1.5 max-[340px]:grid-cols-1 sm:grid-cols-3 lg:grid-cols-4">
          {#each { length: 8 } as _, i (i)}
            <div class="h-10 animate-pulse rounded-lg bg-sunken"></div>
          {/each}
        </div>
      {:else if gridForums.length === 0}
        <div class="flex flex-col items-center py-8 text-center">
          <p class="text-sm font-medium text-ink">暂无关注的贴吧</p>
          <div class="mt-3 flex gap-2">
            <button type="button" class="btn btn-primary h-8 text-xs" onclick={() => (ui.paletteOpen = true)}>
              <Search size={13} />搜索贴吧
            </button>
          </div>
        </div>
      {:else}
        <div class="grid w-full min-w-0 grid-cols-2 gap-2 max-[340px]:grid-cols-1 sm:grid-cols-3 lg:grid-cols-4" data-testid="home-forums-grid">
          {#each visibleForums as forum, __i (uniqueKey(forum.fid, __i))}
            <button
              type="button"
              title={`${forum.fname}${forum.user_level > 0 ? ` · Lv.${forum.user_level}` : ''}${forum.is_sign_in ? ' · 今日已签' : signSnap ? ' · 今日未签' : ''}`}
              class="group flex min-w-0 items-center gap-2 rounded-xl border border-line/70 bg-bg/40 px-2.5 py-2 text-left transition-all hover:border-accent/45 hover:bg-hover active:scale-[0.99] max-md:min-h-[44px] pointer-coarse:min-h-[44px]"
              {@attach prefetchOnIntent(() => swrCache.prefetchForum(forum.fid))}
              onclick={() => openForumItem({ fid: forum.fid, fname: forum.fname, avatar: forum.avatar_url, level: forum.user_level, isSigned: forum.is_sign_in })}
            >
              <Avatar src={forum.avatar_url} name={forum.fname} seed={String(forum.fid)} size={28} square />
              <span class="flex min-w-0 flex-1 flex-col gap-0.5 sm:flex-row sm:items-center sm:gap-1.5">
                <span class="min-w-0 flex-1 truncate text-[13px] leading-snug font-medium text-ink">{forum.fname}</span>
                {#if (data.showModTools && forum.is_bawu) || forum.is_sign_in || forum.user_level > 0}
                  <span class="flex shrink-0 items-center gap-1">
                    {#if data.showModTools && forum.is_bawu}
                      <ShieldCheck size={12} class="shrink-0 text-accent-text" aria-label="管辖贴吧" />
                    {/if}
                    {#if forum.is_sign_in}
                      <span class="inline-flex size-4 items-center justify-center rounded-full bg-ok-soft text-ok-text" aria-label="已签">
                        <Check size={10} />
                      </span>
                    {/if}
                    {#if forum.user_level > 0}
                      <span class="lv-diamond {levelTier(forum.user_level)}" title="Lv.{forum.user_level}">
                        <span>{forum.user_level}</span>
                      </span>
                    {/if}
                  </span>
                {/if}
              </span>
            </button>
          {/each}
        </div>

        {#if gridForums.length > initialCount}
          <div class="mt-2.5 flex justify-center">
            <button
              type="button"
              class="btn btn-quiet h-7 px-3.5 text-xs text-ink-2 hover:text-ink max-md:min-h-9 pointer-coarse:min-h-9"
              onclick={() => (forumsExpanded = !forumsExpanded)}
            >
              {forumsExpanded ? '收起' : `展开全部 ${gridForums.length} 个贴吧`}
            </button>
          </div>
        {/if}
      {/if}
    </section>
  {/if}
</div>

{#if signModalOpen}
  <LazyView loader={loadSignDetail} props={{ onclose: () => (signModalOpen = false) }} fallback="none" />
{/if}
