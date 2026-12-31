<script lang="ts">
  import AlertTriangle from 'lucide-svelte/icons/alert-triangle';
  import { uniqueKey } from '$lib/utils/dedupe';
  import Clock from 'lucide-svelte/icons/clock';
  import FileText from 'lucide-svelte/icons/file-text';
  import Pause from 'lucide-svelte/icons/pause';
  import Pencil from 'lucide-svelte/icons/pencil';
  import Play from 'lucide-svelte/icons/play';
  import Trash2 from 'lucide-svelte/icons/trash-2';
  import { api, errorText } from '$lib/api';
  import Badge from '$lib/components/ui/Badge.svelte';
  import State from '$lib/components/ui/State.svelte';
  import { progress } from '$lib/stores/progress.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import { workspace } from '$lib/stores/workspace.svelte';
  import type { ThreadBumpLogEntry, ThreadBumpTask } from '$lib/types';
  import { forumTitle, fullTime } from '$lib/utils/format';
  import { threadBumpHaltedReason, threadBumpStatus } from '$lib/utils/labels';

  let { fid = undefined, onnavigate }: { fid?: number; onnavigate?: () => void } = $props();

  let tasks = $state<ThreadBumpTask[]>([]);
  let loading = $state(true);
  let busyId = $state<string | null>(null);
  let confirmState = $state<{ id: string; kind: 'run' | 'delete' } | null>(null);
  let expandedLogsId = $state<string | null>(null);
  let logsByTask = $state<Record<string, ThreadBumpLogEntry[]>>({});
  let logsLoadingId = $state<string | null>(null);

  async function load() {
    loading = true;
    try {
      const list = await api.listThreadBumps(fid ? { fid } : undefined);
      tasks = list;
      const map: Record<string, ThreadBumpTask> = { ...progress.threadBumps };
      for (const task of list) map[task.id] = task;
      progress.threadBumps = map;
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    void fid;
    void load();
  });

  // 同步来自实时事件的状态更新
  $effect(() => {
    const live = progress.threadBumps;
    if (!tasks.length) return;
    let changed = false;
    const next = tasks.map((t) => {
      const u = live[t.id];
      if (u && u.updated_at !== t.updated_at) {
        changed = true;
        return u;
      }
      return t;
    });
    if (changed) tasks = next;
  });

  function openThread(task: ThreadBumpTask) {
    onnavigate?.();
    workspace.openThread({ tid: task.tid, fid: task.fid, title: task.thread_title });
  }

  function editTask(task: ThreadBumpTask) {
    ui.bumpTarget = {
      fid: task.fid,
      fname: task.fname,
      tid: task.tid,
      thread_title: task.thread_title,
      account_id: task.account_id,
    };
  }

  async function toggleStatus(task: ThreadBumpTask) {
    if (busyId) return;
    busyId = task.id;
    const resume = task.status !== 'active';
    try {
      const updated = await api.patchThreadBump(task.id, {
        status: resume ? 'active' : 'paused',
        interval_hours: null,
        messages: null,
      });
      tasks = tasks.map((t) => (t.id === updated.id ? updated : t));
      progress.threadBumps = { ...progress.threadBumps, [updated.id]: updated };
      ui.toast(resume ? '已恢复定时维护' : '已暂停定时维护', 'success');
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      busyId = null;
    }
  }

  async function runNow(task: ThreadBumpTask) {
    if (busyId) return;
    busyId = task.id;
    try {
      const entry = await api.runThreadBumpNow(task.id);
      logsByTask = { ...logsByTask, [task.id]: [entry, ...(logsByTask[task.id] ?? [])].slice(0, 15) };
      expandedLogsId = task.id;
      confirmState = null;
      await load();
      if (entry.status === 'ok' || entry.status === 'succeeded' || entry.status === 'executed') {
        ui.toast('已执行一次定时维护', 'success');
      } else {
        ui.toast(entry.error || '本次维护未能完成', 'info');
      }
    } catch (e) {
      ui.toast(errorText(e), 'danger');
      confirmState = null;
    } finally {
      busyId = null;
    }
  }

  async function removeTask(task: ThreadBumpTask) {
    if (busyId) return;
    busyId = task.id;
    try {
      await api.deleteThreadBump(task.id);
      tasks = tasks.filter((t) => t.id !== task.id);
      const next = { ...progress.threadBumps };
      delete next[task.id];
      progress.threadBumps = next;
      confirmState = null;
      ui.toast('已删除维护计划', 'success');
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      busyId = null;
    }
  }

  async function toggleLogs(task: ThreadBumpTask) {
    if (expandedLogsId === task.id) {
      expandedLogsId = null;
      return;
    }
    expandedLogsId = task.id;
    logsLoadingId = task.id;
    try {
      const list = await api.listThreadBumpLogs(task.id, { limit: 15 });
      logsByTask = { ...logsByTask, [task.id]: list };
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      logsLoadingId = null;
    }
  }
</script>

<div class="flex flex-col gap-3">
  <div class="flex items-center justify-between gap-2 text-xs text-ink-3">
    <span class="min-w-0">单帖冷却至少 6 小时，单账号每日最多 5 次；异常自动暂停。</span>
  </div>

  {#if loading && !tasks.length}
    <State compact loading text="正在加载维护计划…" />
  {:else if !tasks.length}
    <p class="rounded-lg border border-dashed border-line py-10 text-center text-xs text-ink-3">
      暂无定时维护计划
    </p>
  {:else}
    <ul class="card max-h-96 divide-y divide-line overflow-y-auto">
      {#each tasks as task, __i (uniqueKey(task.id, __i))}
        {const meta = $derived(threadBumpStatus[task.status])}
        {const halted = $derived(task.status.startsWith('halted_') || task.status === 'failed')}
        {const isConfirming = $derived(confirmState?.id === task.id ? confirmState.kind : null)}
        <li class="px-3.5 py-3">
          <div class="flex items-start justify-between gap-2">
            <button type="button" class="min-w-0 flex-1 text-left" onclick={() => openThread(task)}>
              <div class="flex flex-wrap items-center gap-1.5">
                <span class="truncate text-sm font-medium text-ink">{task.thread_title || '（无标题）'}</span>
                <Badge tone={meta.tone}>{meta.label}</Badge>
              </div>
              <div class="mt-1 flex flex-wrap items-center gap-x-3 gap-y-0.5 text-xs text-ink-3 tabular-nums">
                {#if !fid}<span>{forumTitle(task.fname)}</span>{/if}
                <span class="inline-flex items-center gap-1"><Clock size={11} />每 {task.interval_hours} 小时</span>
                <span>今日 {task.today_executed}/{task.daily_cap || 5}</span>
                <span>已执行 {task.executed_rounds}{task.max_rounds ? `/${task.max_rounds}` : ''} 轮</span>
              </div>
              <div class="mt-0.5 flex flex-wrap items-center gap-x-3 text-[11px] text-ink-3 tabular-nums">
                <span>上次：{task.last_run_at ? fullTime(task.last_run_at) : '尚未执行'}</span>
                <span>下次：{task.status === 'active' && task.next_run_at ? fullTime(task.next_run_at) : '—'}</span>
              </div>
            </button>
          </div>

          {#if halted}
            <div class="mt-2 flex items-start gap-1.5 rounded-md border border-warn/25 bg-warn-soft/50 px-2.5 py-1.5 text-xs text-warn-text">
              <AlertTriangle size={12} class="mt-0.5 shrink-0" />
              <span>{task.last_error || threadBumpHaltedReason[task.status] || '已自动暂停，请检查后再恢复'}</span>
            </div>
          {/if}

          <div class="mt-2 flex flex-wrap items-center gap-1.5">
            <button
              type="button"
              class="btn min-h-8 gap-1 px-2.5 text-xs pointer-coarse:min-h-10"
              disabled={busyId === task.id}
              onclick={() => void toggleStatus(task)}
            >
              {#if task.status === 'active'}
                <Pause size={12} />暂停
              {:else}
                <Play size={12} />恢复
              {/if}
            </button>
            <button
              type="button"
              class="btn min-h-8 gap-1 px-2.5 text-xs pointer-coarse:min-h-10"
              disabled={busyId === task.id}
              onclick={() => (confirmState = { id: task.id, kind: 'run' })}
            >
              <Play size={12} />立即执行
            </button>
            <button
              type="button"
              class="btn btn-quiet min-h-8 gap-1 px-2 text-xs pointer-coarse:min-h-10"
              onclick={() => void toggleLogs(task)}
            >
              <FileText size={12} />日志
            </button>
            <button
              type="button"
              class="btn btn-quiet min-h-8 gap-1 px-2 text-xs pointer-coarse:min-h-10"
              onclick={() => editTask(task)}
            >
              <Pencil size={12} />编辑
            </button>
            <button
              type="button"
              class="btn btn-quiet ml-auto min-h-8 gap-1 px-2 text-xs text-danger-text pointer-coarse:min-h-10"
              disabled={busyId === task.id}
              onclick={() => (confirmState = { id: task.id, kind: 'delete' })}
            >
              <Trash2 size={12} />删除
            </button>
          </div>

          {#if isConfirming}
            <div class="mt-2 flex flex-wrap items-center justify-between gap-2 rounded-md border border-warn/30 bg-warn-soft/50 px-2.5 py-2 text-xs">
              <span class="text-ink">
                {isConfirming === 'delete' ? '确认删除该维护计划？' : '确认立即执行一次维护？会占用今日额度。'}
              </span>
              <div class="flex items-center gap-1.5">
                <button
                  type="button"
                  class="btn min-h-8 px-2.5 text-xs pointer-coarse:min-h-10"
                  onclick={() => (confirmState = null)}
                >
                  取消
                </button>
                <button
                  type="button"
                  class="btn min-h-8 px-2.5 text-xs pointer-coarse:min-h-10 {isConfirming === 'delete' ? 'btn-danger' : 'btn-primary'}"
                  disabled={busyId === task.id}
                  onclick={() => void (isConfirming === 'delete' ? removeTask(task) : runNow(task))}
                >
                  {busyId === task.id ? '处理中…' : isConfirming === 'delete' ? '确认删除' : '确认执行'}
                </button>
              </div>
            </div>
          {/if}

          {#if expandedLogsId === task.id}
            <div class="mt-2 rounded-md border border-line bg-bg/70 px-2.5 py-2">
              {#if logsLoadingId === task.id}
                <p class="py-2 text-center text-xs text-ink-3">正在加载执行日志…</p>
              {:else if logsByTask[task.id]?.length}
                <ul class="max-h-36 divide-y divide-line overflow-y-auto text-xs">
                  {#each logsByTask[task.id] as log, __i (uniqueKey(log.id, __i))}
                    <li class="flex items-start justify-between gap-2 py-1.5">
                      <span class="min-w-0 flex-1 truncate text-ink-2">
                        {log.content_preview || log.error || '维护记录'}
                      </span>
                      <span class="shrink-0 tabular-nums text-ink-3">{fullTime(log.created_at)}</span>
                    </li>
                  {/each}
                </ul>
              {:else}
                <p class="py-2 text-center text-xs text-ink-3">暂无执行记录</p>
              {/if}
            </div>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
</div>
