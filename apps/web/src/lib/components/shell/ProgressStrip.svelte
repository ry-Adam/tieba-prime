<script lang="ts">
  import X from 'lucide-svelte/icons/x';
  import { progress } from '$lib/stores/progress.svelte';

  /** 关注吧与吧务身份的日常同步是后台静默任务，不挂全站横条；仅在用户主动手动同步时由页面自己展示轻量状态 */
  const batchPlan = $derived(progress.activeBatchPlan);
  const batchKindLabel = $derived.by(() => {
    if (!batchPlan) return '';
    switch (batchPlan.kind) {
      case 'purge_user':
        return '清理发言';
      case 'self_clean':
        return '清理本人发言';
      case 'unfollow':
        return '批量取关';
      case 'blacklist_sync':
        return '同步黑名单';
      default:
        return '批量任务';
    }
  });
  const batchDone = $derived(batchPlan ? batchPlan.succeeded + batchPlan.failed + batchPlan.skipped : 0);
  const batchRunning = $derived(batchPlan?.status === 'running');
  const batchPct = $derived.by(() => {
    if (!batchPlan) return 0;
    if (batchPlan.total > 0) {
      return Math.min(100, Math.round((batchDone / batchPlan.total) * 100));
    }
    return batchPlan.status === 'running' ? 18 : 100;
  });
  const batchFailed = $derived(
    batchPlan ? batchPlan.status === 'aborted' || batchPlan.status === 'partial_failed' || batchPlan.failed > 0 : false,
  );
  const batchLabel = $derived.by(() => {
    if (!batchPlan) return '';
    if (batchRunning) {
      return `正在${batchKindLabel} ${batchDone}/${batchPlan.total}（${batchPct}%）…`;
    }
    if (batchPlan.status === 'cancelled') {
      return `已取消${batchKindLabel}（已完成 ${batchPlan.succeeded}/${batchPlan.total}）`;
    }
    if (batchPlan.status === 'aborted') {
      return `${batchKindLabel}已中止：${batchPlan.stopped_reason || '请稍后重试'}（成功 ${batchPlan.succeeded}，失败 ${batchPlan.failed}）`;
    }
    if (batchFailed) {
      return `${batchKindLabel}已完成：成功 ${batchPlan.succeeded}，失败 ${batchPlan.failed}${batchPlan.skipped > 0 ? `，跳过 ${batchPlan.skipped}` : ''}`;
    }
    return `${batchKindLabel}已完成：共处理 ${batchPlan.succeeded} 项${batchPlan.skipped > 0 ? `，跳过 ${batchPlan.skipped}` : ''}`;
  });
</script>

{#if batchPlan}
  <div
    class="relative shrink-0 border-b border-line bg-panel px-4 py-1 text-xs text-ink-2 transition-opacity"
    role="status"
    data-testid="batch-plan-progress"
  >
    <div class="mx-auto flex max-w-[1100px] items-center gap-2.5">
      <span class="min-w-0 flex-1 truncate">{batchLabel}</span>
      <span class="shrink-0 text-ink-3 tabular-nums">{batchPct}%</span>
      {#if !batchRunning}
        <button
          type="button"
          class="flex size-5 shrink-0 items-center justify-center rounded-sm text-ink-3 hover:bg-hover hover:text-ink"
          aria-label="收起进度"
          onclick={() => progress.dismissBatchPlan()}
        >
          <X size={12} />
        </button>
      {/if}
    </div>
    <div class="absolute right-0 bottom-0 left-0 h-0.5 bg-sunken">
      <div
        class="h-full transition-all duration-300 {batchPlan.status === 'aborted' ? 'bg-danger' : batchRunning ? 'bg-accent' : batchFailed ? 'bg-warn' : 'bg-ok'}"
        style="width: {batchPct}%"
      ></div>
    </div>
  </div>
{/if}
