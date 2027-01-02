<script lang="ts">
  import Select from '$lib/components/ui/Select.svelte';
  import AlertTriangle from 'lucide-svelte/icons/alert-triangle';
  import { uniqueKey } from '$lib/utils/dedupe';
  import { api, errorText } from '$lib/api';
  import Modal from '$lib/components/ui/Modal.svelte';
  import Segmented from '$lib/components/ui/Segmented.svelte';
  import Badge from '$lib/components/ui/Badge.svelte';
  import { data } from '$lib/stores/data.svelte';
  import { progress } from '$lib/stores/progress.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import type {
    BatchPlanProgress,
    SelfPostsScanResponse,
    UnfollowPreviewResponse,
  } from '$lib/types';
  import { displayName, forumTitle } from '$lib/utils/format';

  let { accountId, onclose }: { accountId?: string; onclose: () => void } = $props();

  const accounts = $derived(data.accounts.value);
  // svelte-ignore state_referenced_locally
  let selectedId = $state(accountId ?? '');
  let tab = $state<'unfollow' | 'posts'>('unfollow');
  let excludeManaged = $state(true);
  let maxPages = $state(2);
  let busy = $state<string | null>(null);

  let unfollowPreview = $state<UnfollowPreviewResponse | null>(null);
  let selectedFids = $state<number[]>([]);
  let postsPreview = $state<SelfPostsScanResponse | null>(null);
  let result = $state<BatchPlanProgress | null>(null);

  $effect(() => {
    if (!selectedId && accounts.length > 0) {
      selectedId = accounts.find((a) => a.is_default)?.id ?? accounts[0].id;
    }
  });

  const liveProgress = $derived.by(() => {
    const pid = result?.plan_id ?? unfollowPreview?.plan_id ?? postsPreview?.plan_id;
    if (pid && progress.batchPlans[pid]) return progress.batchPlans[pid];
    return result;
  });

  async function scanUnfollow() {
    if (!selectedId || busy) return;
    busy = 'scan-unfollow';
    result = null;
    try {
      const res = await api.previewUnfollow(selectedId, {
        fids: [],
        exclude_managed: excludeManaged,
      });
      unfollowPreview = res;
      selectedFids = res.items.filter((i) => !i.exempt_reason).map((i) => i.fid);
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      busy = null;
    }
  }

  function toggleFid(fid: number) {
    selectedFids = selectedFids.includes(fid)
      ? selectedFids.filter((id) => id !== fid)
      : [...selectedFids, fid];
  }

  async function runUnfollow() {
    if (!unfollowPreview || busy) return;
    if (!selectedFids.length) {
      ui.toast('请至少勾选一个要取关的贴吧', 'info');
      return;
    }
    const chosenFids = [...selectedFids];
    const { ok } = await ui.ask({
      title: `确认取关 ${chosenFids.length} 个贴吧？`,
      body: '取关后不再接收这些贴吧的更新，之后仍可随时重新关注。',
      okLabel: '确认取关',
      danger: true,
    });
    if (!ok) return;
    busy = 'exec-unfollow';
    try {
      const res = await api.executeUnfollow(selectedId, {
        plan_id: unfollowPreview.plan_id,
        selected_fids: chosenFids,
      });
      result = res;
      ui.toast(`取关完成：成功 ${res.succeeded}，失败 ${res.failed}`, res.failed > 0 ? 'info' : 'success');
      void data.forums.load();
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      busy = null;
    }
  }

  async function scanPosts() {
    if (!selectedId || busy) return;
    const clampedPages = Math.min(10, Math.max(1, Math.trunc(Number(maxPages) || 1)));
    maxPages = clampedPages;
    busy = 'scan-posts';
    result = null;
    try {
      postsPreview = await api.scanSelfPosts(selectedId, {
        fid: null,
        max_pages: clampedPages,
        include_threads: true,
        include_posts: true,
      });
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      busy = null;
    }
  }

  async function runDeletePosts() {
    if (!postsPreview || busy) return;
    const total = postsPreview.threads_count + postsPreview.posts_count;
    if (!total) return;
    const { ok } = await ui.ask({
      title: `确认删除扫描到的 ${total} 条本人发言？`,
      body: '此操作不可撤销。删除后无法从本软件恢复。',
      okLabel: '确认删除',
      danger: true,
    });
    if (!ok) return;
    busy = 'exec-posts';
    try {
      const res = await api.deleteSelfPosts(selectedId, {
        plan_id: postsPreview.plan_id,
      });
      result = res;
      ui.toast(`清理完成：成功 ${res.succeeded}，失败 ${res.failed}`, res.failed > 0 ? 'info' : 'success');
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      busy = null;
    }
  }
</script>

<Modal title="账号整理" width={560} {onclose}>
  <div class="flex flex-col gap-4">
    <div class="flex flex-wrap items-center justify-between gap-2">
      <Segmented
        bind:value={tab}
        label="整理项目"
        options={[
          { value: 'unfollow', label: '批量取关贴吧' },
          { value: 'posts', label: '清理我的历史发言' },
        ]}
      />
      {#if accounts.length > 1}
        <Select
          class="h-8 w-auto min-w-32 text-xs max-md:min-h-9 pointer-coarse:min-h-9"
          bind:value={selectedId}
          ariaLabel="选择账号"
          title="选择账号"
          options={accounts.map((acc) => ({ value: acc.id, label: acc.label || displayName(acc) }))}
        />
      {/if}
    </div>

    {#if tab === 'unfollow'}
      <div class="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-line bg-bg/60 p-3 text-sm">
        <label class="flex items-center gap-2 text-ink-2">
          <input type="checkbox" bind:checked={excludeManaged} />
          默认排除我担任吧务的贴吧
        </label>
        <button type="button" class="btn h-8 text-xs max-md:min-h-9 pointer-coarse:min-h-9" disabled={busy !== null} onclick={() => void scanUnfollow()}>
          {busy === 'scan-unfollow' ? '扫描中…' : '预扫关注列表'}
        </button>
      </div>

      {#if unfollowPreview}
        <div class="text-xs text-ink-3">
          可取关 <span class="font-medium text-ink">{unfollowPreview.eligible_count}</span> 个，已保护排除 {unfollowPreview.excluded_count} 个，已勾选 {selectedFids.length} 个。
        </div>
        <ul class="card max-h-64 divide-y divide-line overflow-y-auto">
          {#each unfollowPreview.items as item, __i (uniqueKey(item.fid, __i))}
            <li class="flex items-center gap-2.5 px-3 py-2 text-sm">
              <input
                type="checkbox"
                checked={selectedFids.includes(item.fid)}
                disabled={Boolean(item.exempt_reason)}
                onchange={() => toggleFid(item.fid)}
              />
              <span class="min-w-0 flex-1 truncate text-ink">{forumTitle(item.fname)}</span>
              <span class="text-xs tabular-nums text-ink-3">{item.member_num} 关注</span>
              {#if item.exempt_reason}
                <Badge tone="neutral">{item.exempt_reason}</Badge>
              {/if}
            </li>
          {/each}
        </ul>
      {/if}
    {:else}
      <div class="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-line bg-bg/60 p-3 text-sm">
        <label class="flex items-center gap-2 text-ink-2">
          扫描页数
          <input type="number" min="1" max="10" class="field h-8 w-16 text-xs tabular-nums max-md:min-h-9 pointer-coarse:min-h-9" bind:value={maxPages} />
        </label>
        <button type="button" class="btn h-8 text-xs max-md:min-h-9 pointer-coarse:min-h-9" disabled={busy !== null} onclick={() => void scanPosts()}>
          {busy === 'scan-posts' ? '扫描中…' : '预扫历史发言'}
        </button>
      </div>

      <div class="flex items-start gap-2 rounded-lg border border-warn/30 bg-warn-soft/50 px-3 py-2 text-xs text-warn-text">
        <AlertTriangle size={14} class="mt-0.5 shrink-0" />
        <span>删除自己的历史主题帖和回复属于不可逆操作，请先预扫核对样本后再确认执行。</span>
      </div>

      {#if postsPreview}
        {#if postsPreview.warnings?.length}
          <div class="flex flex-col gap-1 rounded-lg border border-warn/30 bg-warn-soft/50 px-3 py-2 text-xs text-warn-text">
            {#each postsPreview.warnings as w, i (i)}
              <span class="flex items-start gap-1.5"><AlertTriangle size={12} class="mt-0.5 shrink-0" />{w}</span>
            {/each}
          </div>
        {/if}
        <div class="rounded-lg border border-line p-3 text-sm text-ink">
          已扫描到主题帖 <span class="font-semibold tabular-nums">{postsPreview.threads_count}</span> 条、回复 <span class="font-semibold tabular-nums">{postsPreview.posts_count}</span> 条。
          {#if postsPreview.sample_items.length < postsPreview.threads_count + postsPreview.posts_count}
            <span class="ml-1 text-xs text-ink-3">（预览前 {postsPreview.sample_items.length} / 共 {postsPreview.threads_count + postsPreview.posts_count} 条）</span>
          {/if}
        </div>
        {#if postsPreview.sample_items.length}
          <ul class="card max-h-56 divide-y divide-line overflow-y-auto text-xs">
            {#each postsPreview.sample_items as sample, idx (uniqueKey(`${sample.tid}:${sample.pid}:${idx}`, idx))}
              <li class="px-3 py-2">
                <span class="font-medium text-ink">{sample.is_thread ? '主题' : '回复'}</span>
                <span class="ml-2 text-ink-2">{sample.title || sample.snippet}</span>
              </li>
            {/each}
          </ul>
        {/if}
      {/if}
    {/if}

    {#if liveProgress}
      <div class="rounded-lg border border-line bg-bg/70 p-3 text-xs text-ink-2">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <span>
            {liveProgress.status === 'running' ? '正在执行…' : '处理完成'}
            （成功 {liveProgress.succeeded} / 失败 {liveProgress.failed} / 共 {liveProgress.total}）
          </span>
          {#if liveProgress.stopped_reason}
            <span class="text-danger-text">{liveProgress.stopped_reason}</span>
          {/if}
        </div>
        <div class="mt-2 h-1.5 w-full overflow-hidden rounded-full bg-sunken">
          <div
            class="h-full bg-accent transition-all"
            style="width: {liveProgress.total > 0 ? Math.round(((liveProgress.succeeded + liveProgress.failed + liveProgress.skipped) / liveProgress.total) * 100) : 0}%"
          ></div>
        </div>
      </div>
    {/if}
  </div>

  {#snippet footer()}
    <button type="button" class="btn" onclick={onclose}>关闭</button>
    {#if tab === 'unfollow' && unfollowPreview && selectedFids.length}
      <button type="button" class="btn btn-danger" disabled={busy !== null} onclick={() => void runUnfollow()}>
        {busy === 'exec-unfollow' ? '取关中…' : `确认取关 (${selectedFids.length})`}
      </button>
    {:else if tab === 'posts' && postsPreview && postsPreview.threads_count + postsPreview.posts_count > 0}
      <button type="button" class="btn btn-danger" disabled={busy !== null} onclick={() => void runDeletePosts()}>
        {busy === 'exec-posts' ? '删除中…' : `确认删除 (${postsPreview.threads_count + postsPreview.posts_count})`}
      </button>
    {/if}
  {/snippet}
</Modal>
