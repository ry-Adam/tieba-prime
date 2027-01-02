<script lang="ts">
  import Check from 'lucide-svelte/icons/check';
  import { uniqueKey } from '$lib/utils/dedupe';
  import { api, errorText } from '$lib/api';
  import { getBeijingDateKey } from '$lib/utils/beijing-date';
  import Modal from '$lib/components/ui/Modal.svelte';
  import State from '$lib/components/ui/State.svelte';
  import Badge from '$lib/components/ui/Badge.svelte';
  import { data } from '$lib/stores/data.svelte';
  import { progress } from '$lib/stores/progress.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import type { SignLogEntry } from '$lib/types';
  import { displayName, forumTitle } from '$lib/utils/format';

  let { onclose }: { onclose: () => void } = $props();

  let logs = $state<SignLogEntry[]>([]);
  let loading = $state(true);
  let busy = $state<string | null>(null);

  const statuses = $derived(progress.signStatuses);

  const statusTone = (status: string): 'success' | 'warn' | 'danger' | 'neutral' => {
    if (status === 'success' || status === 'already_signed') return 'success';
    if (status === 'failed' || status === 'risk_control' || status === 'auth_expired') return 'danger';
    return 'neutral';
  };

  const statusLabel = (status: string): string => {
    switch (status) {
      case 'success':
        return '已签到';
      case 'already_signed':
        return '今日已签';
      case 'failed':
        return '失败';
      case 'risk_control':
        return '已停机（遇验证）';
      case 'auth_expired':
        return '登录已过期';
      case 'skipped':
        return '已跳过';
      default:
        return '待签到';
    }
  };

  async function refresh() {
    loading = true;
    try {
      const todayCst = getBeijingDateKey();
      progress.ensureSignDateCurrent(todayCst);
      const [, logList] = await Promise.all([
        progress.loadSignStatus(),
        api.sign.logs({ date: todayCst, limit: 200 }),
      ]);
      // 仅展示今日（北京时间）的签到记录，杜绝昨日记录混入“今日签到明细”
      logs = logList.filter((item) => item.sign_date_cst === todayCst);
      const activeAccId = data.defaultAccount?.id;
      if (activeAccId) {
        progress.reconcileSignSnapshot(
          logs
            .filter((item) => item.account_id === activeAccId)
            .map((item) => ({
              fid: Number(item.fid),
              status: item.status,
              sign_date_cst: item.sign_date_cst,
            })),
          { dateCst: todayCst, replace: true },
        );
      }
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    void refresh();
  });

  async function catchUp() {
    busy = 'catch-up';
    try {
      const results = await api.sign.catchUp();
      const signed = results.reduce((n, r) => n + r.signed, 0);
      const failed = results.reduce((n, r) => n + r.failed, 0);
      ui.toast(
        failed > 0 ? `补签完成：成功 ${signed} 个，失败 ${failed} 个` : `补签完成：新签 ${signed} 个`,
        failed > 0 ? 'info' : 'success',
      );
      void data.loadSignForums(true);
      await refresh();
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      busy = null;
    }
  }

  async function signAll() {
    busy = 'all';
    try {
      const results = await api.sign.all();
      const signed = results.reduce((n, r) => n + r.signed, 0);
      const already = results.reduce((n, r) => n + r.already_signed, 0);
      const failed = results.reduce((n, r) => n + r.failed, 0);
      ui.toast(
        `签到完成：新签 ${signed}，已签 ${already}${failed > 0 ? `，失败 ${failed}` : ''}`,
        failed > 0 ? 'info' : 'success',
      );
      void data.loadSignForums(true);
      await refresh();
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      busy = null;
    }
  }

  async function retryOne(entry: SignLogEntry) {
    busy = `${entry.account_id}:${entry.fid}`;
    try {
      const next = await api.sign.forum({ account_id: entry.account_id, fid: entry.fid, fname: entry.fname });
      ui.toast(
        next.status === 'success' || next.status === 'already_signed'
          ? `${forumTitle(entry.fname)}签到成功`
          : next.message || '签到未成功',
        next.status === 'success' || next.status === 'already_signed' ? 'success' : 'danger',
      );
      if (next.status === 'success' || next.status === 'already_signed') {
        data.markForumSigned(Number(entry.fid));
      }
      await refresh();
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      busy = null;
    }
  }

  const accountName = (id: string) => {
    const acc = data.accounts.value.find((a) => a.id === id);
    return acc ? acc.label || displayName(acc) : id;
  };
</script>

<Modal title="今日签到明细" width={540} {onclose}>
  {#if loading}
    <State compact loading text="正在读取签到状态…" />
  {:else}
    <div class="flex flex-col gap-4">
      {#if statuses.length}
        <div class="grid gap-2 sm:grid-cols-2">
          {#each statuses as s, __i (uniqueKey(s.account_id, __i))}
            <div class="rounded-lg border border-line bg-bg/60 p-3">
              <div class="flex items-center justify-between gap-2">
                <span class="truncate text-sm font-medium text-ink">{s.account_label || s.nick_name}</span>
                <span class="text-xs tabular-nums text-ink-3">{s.sign_date_cst}</span>
              </div>
              <div class="mt-2 flex flex-wrap items-center gap-2 text-xs">
                <Badge tone="success">已签 {s.signed_count + s.already_signed_count}/{s.total_forums}</Badge>
                {#if s.failed_count > 0}<Badge tone="danger">失败 {s.failed_count}</Badge>{/if}
                {#if s.pending_count > 0}<Badge tone="warn">待签 {s.pending_count}</Badge>{/if}
              </div>
              {#if s.stopped_reason}
                <p class="mt-2 text-xs text-danger-text">{s.stopped_reason}</p>
              {/if}
            </div>
          {/each}
        </div>
      {/if}

      <div>
        <h4 class="mb-2 text-xs font-medium text-ink-3">各吧签到记录</h4>
        {#if logs.length}
          <ul class="card max-h-72 divide-y divide-line overflow-y-auto">
            {#each logs as entry, __i (uniqueKey(`${entry.account_id}:${entry.fid}:${entry.sign_date_cst}`, __i))}
              <li class="flex items-center gap-3 px-3 py-2 text-sm">
                <div class="min-w-0 flex-1">
                  <div class="flex items-center gap-2">
                    <span class="truncate font-medium text-ink">{forumTitle(entry.fname)}</span>
                    <Badge tone={statusTone(entry.status)}>{statusLabel(entry.status)}</Badge>
                  </div>
                  <p class="truncate text-xs text-ink-3">
                    {accountName(entry.account_id)}{entry.exp_gain > 0 ? ` · 经验 +${entry.exp_gain}` : ''}{entry.message ? ` · ${entry.message}` : ''}
                  </p>
                </div>
                {#if entry.status === 'failed'}
                  <button
                    type="button"
                    class="btn btn-quiet h-7 px-2 text-xs"
                    disabled={busy !== null}
                    onclick={() => void retryOne(entry)}
                  >
                    补签
                  </button>
                {:else if entry.status === 'success' || entry.status === 'already_signed'}
                  <Check size={14} class="shrink-0 text-ok-text" />
                {/if}
              </li>
            {/each}
          </ul>
        {:else}
          <p class="rounded-lg border border-dashed border-line py-8 text-center text-xs text-ink-3">
            今日暂无签到记录
          </p>
        {/if}
      </div>
    </div>
  {/if}

  {#snippet footer()}
    <button type="button" class="btn" disabled={busy !== null} onclick={() => void catchUp()}>
      {busy === 'catch-up' ? '补签中…' : '补签失败/漏签'}
    </button>
    <button type="button" class="btn btn-primary" disabled={busy !== null} onclick={() => void signAll()}>
      {busy === 'all' ? '签到中…' : '一键签到'}
    </button>
  {/snippet}
</Modal>
