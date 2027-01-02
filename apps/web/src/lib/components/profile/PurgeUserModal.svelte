<script lang="ts">
  import Select from '$lib/components/ui/Select.svelte';
  import AlertTriangle from 'lucide-svelte/icons/alert-triangle';
  import { api, errorText } from '$lib/api';
  import Modal from '$lib/components/ui/Modal.svelte';
  import Badge from '$lib/components/ui/Badge.svelte';
  import { progress } from '$lib/stores/progress.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import type { BatchPlanProgress, Forum, PurgeUserPreviewResponse } from '$lib/types';
  import { forumTitle } from '$lib/utils/format';

  let {
    forum,
    portrait,
    nickName,
    onclose,
  }: {
    forum: Forum;
    portrait: string;
    nickName: string;
    onclose: () => void;
  } = $props();

  let maxPages = $state(2);
  let includeThreads = $state(true);
  let includePosts = $state(true);
  let busy = $state<'preview' | 'execute' | null>(null);
  let preview = $state<PurgeUserPreviewResponse | null>(null);
  let scannedOpts = $state<{ maxPages: number; includeThreads: boolean; includePosts: boolean } | null>(null);
  let result = $state<BatchPlanProgress | null>(null);

  const previewStale = $derived(
    !!preview &&
      !!scannedOpts &&
      (scannedOpts.includeThreads !== includeThreads ||
        scannedOpts.includePosts !== includePosts ||
        scannedOpts.maxPages !== maxPages),
  );

  const liveProgress = $derived.by(() => {
    const pid = result?.plan_id ?? preview?.plan_id;
    if (pid && progress.batchPlans[pid]) return progress.batchPlans[pid];
    return result;
  });

  async function scan() {
    busy = 'preview';
    result = null;
    const reqOpts = { maxPages, includeThreads, includePosts };
    try {
      const next = await api.previewPurgeUser(forum.fid, {
        target: portrait || nickName,
        max_pages: reqOpts.maxPages,
        include_threads: reqOpts.includeThreads,
        include_posts: reqOpts.includePosts,
      });
      preview = next;
      scannedOpts = reqOpts;
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      busy = null;
    }
  }

  async function execute() {
    if (!preview || preview.exempt_reason) return;
    if (previewStale) {
      ui.toast('筛选范围已变更，请先重新预扫', 'info');
      return;
    }
    const total = (includeThreads ? preview.threads_count : 0) + (includePosts ? preview.posts_count : 0);
    if (!total) return;
    const cascadeWarning =
      includeThreads && preview.threads_count > 0
        ? `\n\n注意：包含 ${preview.threads_count} 个主题帖。删除主题帖会级联删除这些帖子内所有其他用户的回复，且操作无法撤销！`
        : '';
    const { ok } = await ui.ask({
      title: `确认清理「${preview.target_nick_name || nickName}」的 ${total} 条发言？`,
      body: `将删除 TA 在${forumTitle(forum.fname)}中被扫描到的主题与回复，执行前已自动跳过吧务及受保护账号。${cascadeWarning}`,
      okLabel: '确认清理',
      danger: true,
    });
    if (!ok) return;
    busy = 'execute';
    try {
      result = await api.executePurgeUser(forum.fid, {
        plan_id: preview.plan_id,
      });
      ui.toast(
        `清理完成：成功 ${result.succeeded}${result.failed > 0 ? `，失败 ${result.failed}` : ''}`,
        result.failed > 0 ? 'info' : 'success',
      );
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      busy = null;
    }
  }

  $effect(() => {
    void scan();
  });
</script>

<Modal title="清理 TA 在{forumTitle(forum.fname)}的发言历史" width={540} {onclose}>
  <div class="flex flex-col gap-4">
    <div class="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-line bg-bg/60 p-3 text-xs">
      <div class="flex items-center gap-2 text-ink-2">
        <span>扫描深度</span>
        <Select
          class="h-7 w-28 text-xs"
          title="选择扫描深度"
          bind:value={maxPages}
          options={[{ value: 1, label: '近 1 页' }, { value: 2, label: '近 2 页' }, { value: 5, label: '近 5 页' }]}
        />
      </div>
      <button type="button" class="btn h-7 text-xs" disabled={busy !== null} onclick={() => void scan()}>
        {busy === 'preview' ? '正在预扫…' : '重新预扫'}
      </button>
    </div>

    {#if preview}
      {#if preview.exempt_reason}
        <div class="flex items-start gap-2 rounded-lg border border-warn/30 bg-warn-soft/50 p-3 text-xs text-warn-text">
          <AlertTriangle size={14} class="mt-0.5 shrink-0" />
          <span>{preview.exempt_reason}</span>
        </div>
      {:else}
        <div class="grid grid-cols-3 gap-2 text-xs">
          <div class="rounded-lg border border-line p-2.5">
            <div class="text-ink-3">主题帖</div>
            <div class="mt-0.5 text-base font-semibold tabular-nums text-ink">{preview.threads_count}</div>
          </div>
          <div class="rounded-lg border border-line p-2.5">
            <div class="text-ink-3">回复</div>
            <div class="mt-0.5 text-base font-semibold tabular-nums text-ink">{preview.posts_count}</div>
          </div>
          <div class="rounded-lg border border-line p-2.5">
            <div class="text-ink-3">自动豁免</div>
            <div class="mt-0.5 text-base font-semibold tabular-nums text-ink">{preview.exempt_count}</div>
          </div>
        </div>

        <div class="flex flex-wrap gap-4 text-xs text-ink-2">
          <label class="flex items-center gap-1.5">
            <input type="checkbox" bind:checked={includeThreads} />
            包含主题帖 ({preview.threads_count})
          </label>
          <label class="flex items-center gap-1.5">
            <input type="checkbox" bind:checked={includePosts} />
            包含回复 ({preview.posts_count})
          </label>
        </div>

        {#if includeThreads && preview.threads_count > 0}
          <div
            class="flex items-start gap-2 rounded-lg border border-danger/35 bg-danger-soft/60 p-3 text-xs leading-relaxed text-danger-text"
            role="alert"
            data-testid="purge-thread-cascade-warning"
          >
            <AlertTriangle size={14} class="mt-0.5 shrink-0" />
            <span>
              高危提示：本次清理包含 <strong class="font-semibold tabular-nums">{preview.threads_count}</strong> 个主题帖。删除主题帖会级联删除帖内所有其他用户的全部回复，且无法撤销！
            </span>
          </div>
        {/if}

        {#if preview.sample_items.length}
          <ul class="card max-h-48 divide-y divide-line overflow-y-auto text-xs">
            {#each preview.sample_items as s, idx (`${s.tid}:${s.pid}:${idx}`)}
              <li class="flex items-start gap-2 px-3 py-2">
                <Badge tone="neutral">{s.is_thread ? '主题' : '回复'}</Badge>
                <span class="min-w-0 flex-1 text-ink-2">{s.title || s.snippet}</span>
              </li>
            {/each}
          </ul>
        {/if}
      {/if}
    {/if}

    {#if liveProgress}
      <div class="rounded-lg border border-line bg-bg/70 p-3 text-xs text-ink-2">
        <div class="flex items-center justify-between gap-2">
          <span>
            {liveProgress.status === 'running' ? '正在清理…' : '执行完成'}（成功 {liveProgress.succeeded} / 失败 {liveProgress.failed} / 共 {liveProgress.total}）
          </span>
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
    {#if preview && !preview.exempt_reason && (preview.threads_count + preview.posts_count > 0)}
      {#if previewStale}
        <button
          type="button"
          class="btn btn-primary"
          disabled={busy !== null || (!includeThreads && !includePosts)}
          onclick={() => void scan()}
        >
          {busy === 'preview' ? '预扫中…' : '重新预扫'}
        </button>
      {:else}
        <button
          type="button"
          class="btn btn-danger"
          disabled={busy !== null || (!includeThreads && !includePosts)}
          onclick={() => void execute()}
        >
          {busy === 'execute' ? '清理中…' : '确认清理'}
        </button>
      {/if}
    {/if}
  {/snippet}
</Modal>
