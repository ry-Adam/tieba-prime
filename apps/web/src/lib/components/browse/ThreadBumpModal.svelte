<script lang="ts">
  import AlertTriangle from 'lucide-svelte/icons/alert-triangle';
  import { uniqueKey } from '$lib/utils/dedupe';
  import Clock from 'lucide-svelte/icons/clock';
  import Play from 'lucide-svelte/icons/play';
  import Plus from 'lucide-svelte/icons/plus';
  import Trash2 from 'lucide-svelte/icons/trash-2';
  import { api, errorText } from '$lib/api';
  import Badge from '$lib/components/ui/Badge.svelte';
  import InfoTip from '$lib/components/ui/InfoTip.svelte';
  import Modal from '$lib/components/ui/Modal.svelte';
  import State from '$lib/components/ui/State.svelte';
  import Switch from '$lib/components/ui/Switch.svelte';
  import { data } from '$lib/stores/data.svelte';
  import { progress } from '$lib/stores/progress.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import type { ThreadBumpLogEntry, ThreadBumpTask } from '$lib/types';
  import { displayName, forumTitle, fullTime } from '$lib/utils/format';
  import { threadBumpHaltedReason, threadBumpStatus } from '$lib/utils/labels';

  interface BumpTarget {
    fid: number;
    fname: string;
    tid: number;
    thread_title: string;
    account_id?: string | null;
  }

  let { target, onclose }: { target: BumpTarget; onclose: () => void } = $props();

  const INTERVAL_OPTIONS = [
    { value: 6, label: '每 6 小时' },
    { value: 12, label: '每 12 小时' },
    { value: 24, label: '每 24 小时' },
    { value: 48, label: '每 48 小时' },
    { value: 72, label: '每 72 小时' },
  ] as const;

  const PURE_SYMBOL_RE = /^[\s\d\p{P}\p{S}]+$/u;

  let loading = $state(true);
  let busy = $state<null | 'save' | 'toggle' | 'run' | 'delete'>(null);
  let existing = $state<ThreadBumpTask | null>(null);
  let logs = $state<ThreadBumpLogEntry[]>([]);
  let accountId = $state('');
  let intervalHours = $state(24);
  let maxRoundsText = $state<string | number | null>('');
  let messages = $state<string[]>([
    '顶一下原帖，补充最新进展供后续查阅。',
    '内容已复核整理，欢迎大家按吧规交流。',
  ]);
  let confirmAction = $state<null | 'run' | 'delete'>(null);
  let formError = $state<string | null>(null);

  const accounts = $derived(data.accounts.value);
  const dailyCap = $derived(existing?.daily_cap || 5);
  const todayUsed = $derived(existing?.today_executed ?? 0);
  const isHalted = $derived(Boolean(existing && (existing.status.startsWith('halted_') || existing.status === 'failed')));

  function applyTask(task: ThreadBumpTask) {
    existing = task;
    accountId = task.account_id;
    intervalHours = INTERVAL_OPTIONS.some((o) => o.value === task.interval_hours)
      ? task.interval_hours
      : Math.max(6, task.interval_hours);
    maxRoundsText = task.max_rounds ? String(task.max_rounds) : '';
    messages = task.messages.length ? [...task.messages] : [''];
    progress.threadBumps = { ...progress.threadBumps, [task.id]: task };
  }

  let loadSeq = 0;

  async function loadExisting() {
    const mine = ++loadSeq;
    const tid = target.tid;
    loading = true;
    formError = null;
    accountId = target.account_id || data.defaultAccount?.id || accounts[0]?.id || '';
    try {
      const list = await api.listThreadBumps({ tid });
      if (mine !== loadSeq || target.tid !== tid) return;
      const found = list.find((t) => t.tid === tid) ?? null;
      if (found) {
        applyTask(found);
        try {
          const fetchedLogs = await api.listThreadBumpLogs(found.id, { limit: 10 });
          if (mine !== loadSeq || target.tid !== tid) return;
          logs = fetchedLogs;
        } catch {
          if (mine === loadSeq) logs = [];
        }
      }
    } catch (e) {
      if (mine === loadSeq) formError = errorText(e);
    } finally {
      if (mine === loadSeq) loading = false;
    }
  }

  $effect(() => {
    void target.tid;
    void loadExisting();
    return () => {
      loadSeq += 1;
    };
  });

  function addMessage() {
    if (messages.length >= 10) return;
    messages = [...messages, ''];
  }

  function removeMessage(index: number) {
    if (messages.length <= 1) return;
    messages = messages.filter((_, i) => i !== index);
  }

  function validateMessages(): string[] | null {
    const cleaned = messages.map((m) => m.trim()).filter(Boolean);
    if (!cleaned.length) {
      formError = '请至少填写一条有意义的维护说明';
      return null;
    }
    for (let i = 0; i < cleaned.length; i++) {
      const item = cleaned[i];
      if (item.length < 5) {
        formError = `第 ${i + 1} 条维护说明至少需要 5 个字符`;
        return null;
      }
      if (PURE_SYMBOL_RE.test(item)) {
        formError = `第 ${i + 1} 条维护说明不能仅由数字、空格或符号组成`;
        return null;
      }
    }
    formError = null;
    return cleaned;
  }

  function parseMaxRounds(): number | null | 'invalid' {
    const raw = String(maxRoundsText ?? '').trim();
    if (!raw) return null;
    const n = Number.parseInt(raw, 10);
    if (!Number.isFinite(n) || n < 1 || n > 1000) {
      formError = '最大轮数请填写 1–1000 的整数，或留空表示不限轮数';
      return 'invalid';
    }
    return n;
  }

  async function save() {
    if (busy) return;
    const cleaned = validateMessages();
    if (!cleaned) return;
    const maxRounds = parseMaxRounds();
    if (maxRounds === 'invalid') return;

    busy = 'save';
    try {
      if (existing) {
        const updated = await api.patchThreadBump(existing.id, {
          status: null,
          interval_hours: Math.max(6, intervalHours),
          max_rounds: maxRounds,
          messages: cleaned,
        });
        applyTask(updated);
        ui.toast('维护计划已更新', 'success');
      } else {
        const created = await api.createThreadBump({
          account_id: accountId || null,
          fid: target.fid,
          fname: target.fname,
          tid: target.tid,
          thread_title: target.thread_title || '（无标题）',
          interval_hours: Math.max(6, intervalHours),
          max_rounds: maxRounds,
          messages: cleaned,
        });
        applyTask(created);
        ui.toast('已启用定时维护计划', 'success');
      }
      confirmAction = null;
    } catch (e) {
      formError = errorText(e);
    } finally {
      busy = null;
    }
  }

  async function toggleEnabled(enabled: boolean) {
    if (!existing || busy) return;
    busy = 'toggle';
    formError = null;
    try {
      const updated = await api.patchThreadBump(existing.id, {
        status: enabled ? 'active' : 'paused',
        interval_hours: null,
        messages: null,
      });
      applyTask(updated);
      ui.toast(enabled ? '已恢复定时维护' : '已暂停定时维护', 'success');
    } catch (e) {
      formError = errorText(e);
    } finally {
      busy = null;
    }
  }

  async function runNow() {
    if (!existing || busy) return;
    busy = 'run';
    formError = null;
    try {
      const entry = await api.runThreadBumpNow(existing.id);
      logs = [entry, ...logs].slice(0, 10);
      confirmAction = null;
      const refreshed = await api.listThreadBumps({ tid: target.tid });
      const found = refreshed.find((t) => t.id === existing?.id);
      if (found) applyTask(found);
      if (entry.status === 'ok' || entry.status === 'succeeded' || entry.status === 'executed') {
        ui.toast('已执行一次定时维护', 'success');
      } else {
        ui.toast(entry.error || '本次维护未能完成，请查看记录', 'info');
      }
    } catch (e) {
      formError = errorText(e);
      confirmAction = null;
    } finally {
      busy = null;
    }
  }

  async function removeTask() {
    if (!existing || busy) return;
    busy = 'delete';
    formError = null;
    try {
      await api.deleteThreadBump(existing.id);
      const next = { ...progress.threadBumps };
      delete next[existing.id];
      progress.threadBumps = next;
      ui.toast('已删除该定时维护计划', 'success');
      onclose();
    } catch (e) {
      formError = errorText(e);
      confirmAction = null;
    } finally {
      busy = null;
    }
  }
</script>

<Modal title="定时维护回帖" width={540} {onclose}>
  {#if loading}
    <State compact loading text="正在加载维护配置…" />
  {:else}
    <div class="flex flex-col gap-4">
      <div class="rounded-lg border border-line bg-sunken/60 px-3.5 py-2.5">
        <div class="flex items-center justify-between gap-2">
          <span class="truncate text-sm font-medium text-ink">{target.thread_title || '（无标题）'}</span>
          {#if existing}
            {const meta = $derived(threadBumpStatus[existing.status])}
            <Badge tone={meta.tone}>{meta.label}</Badge>
          {/if}
        </div>
        <div class="mt-1 flex flex-wrap items-center gap-x-3 gap-y-1 text-xs text-ink-3">
          <span>{forumTitle(target.fname)}</span>
          <span class="inline-flex items-center gap-1 tabular-nums">
            <Clock size={12} />今日额度：已用 {todayUsed} / {dailyCap} 次
          </span>
          {#if existing}
            <span class="tabular-nums">累计已执行 {existing.executed_rounds} 轮</span>
          {/if}
        </div>
      </div>

      {#if existing && isHalted}
        <div class="flex items-start gap-2 rounded-lg border border-warn/30 bg-warn-soft/60 px-3 py-2 text-xs text-warn-text">
          <AlertTriangle size={14} class="mt-0.5 shrink-0" />
          <div class="min-w-0">
            <p class="font-medium">{threadBumpHaltedReason[existing.status] || '任务已自动暂停，请检查后决定是否恢复'}</p>
            {#if existing.last_error}
              <p class="mt-0.5 text-ink-2">{existing.last_error}</p>
            {/if}
          </div>
        </div>
      {/if}

      {#if existing}
        <div class="flex items-center justify-between gap-3 rounded-lg border border-line px-3.5 py-2.5">
          <div class="min-w-0">
            <p class="text-sm font-medium text-ink">启用状态</p>
            <p class="text-xs text-ink-3">
              {#if existing.status === 'active' && existing.next_run_at}
                下次计划执行：{fullTime(existing.next_run_at)}
              {:else if existing.status === 'paused'}
                已手动暂停，不会自动执行
              {:else if existing.status === 'completed'}
                已达到设定轮数并完成
              {:else}
                确认问题解决后可重新打开开关恢复
              {/if}
            </p>
          </div>
          <Switch
            checked={existing.status === 'active'}
            disabled={busy !== null}
            label="启用定时维护"
            onchange={(v) => void toggleEnabled(v)}
          />
        </div>
      {:else if accounts.length > 1}
        <div>
          <label class="mb-1.5 block text-xs font-medium text-ink-3" for="bump-account-select">执行账号</label>
          <select id="bump-account-select" class="field h-9 w-full text-sm" bind:value={accountId}>
            {#each accounts as acc, __i (uniqueKey(acc.id, __i))}
              <option value={acc.id}>{acc.label || displayName(acc)}</option>
            {/each}
          </select>
        </div>
      {/if}

      <div class="grid gap-3 sm:grid-cols-2">
        <div>
          <p class="mb-1.5 text-xs font-medium text-ink-3">维护间隔（最低 6 小时）</p>
          <select class="field h-9 w-full text-sm" bind:value={intervalHours}>
            {#each INTERVAL_OPTIONS as opt (opt.value)}
              <option value={opt.value}>{opt.label}</option>
            {/each}
          </select>
        </div>
        <div>
          <label class="mb-1.5 block text-xs font-medium text-ink-3" for="bump-max-rounds">最大轮数（可选）</label>
          <input
            id="bump-max-rounds"
            type="number"
            min="1"
            max="1000"
            class="field h-9 w-full text-sm tabular-nums"
            placeholder="留空表示不限"
            bind:value={maxRoundsText}
          />
        </div>
      </div>

      <div>
        <div class="mb-1.5 flex items-center justify-between gap-2">
          <div class="flex items-center gap-1.5">
            <p class="text-xs font-medium text-ink-3">轮换维护说明（每条 ≥ 5 字符）</p>
            <InfoTip text="连续两次不会发送完全相同的正文，建议填写进度更新或整理说明" label="轮换维护说明" />
          </div>
          {#if messages.length < 10}
            <button
              type="button"
              class="btn btn-quiet min-h-8 shrink-0 gap-1 px-2 text-xs pointer-coarse:min-h-10"
              onclick={addMessage}
            >
              <Plus size={13} />加一条
            </button>
          {/if}
        </div>
        <div class="flex flex-col gap-2">
          {#each messages as _, i (i)}
            <div class="flex items-start gap-2">
              <textarea
                rows="2"
                class="field min-h-[60px] flex-1 resize-y py-2 text-sm leading-relaxed"
                placeholder={`第 ${i + 1} 条维护说明，例如：补充本帖最新进度说明，方便吧友查阅。`}
                bind:value={messages[i]}
              ></textarea>
              {#if messages.length > 1}
                <button
                  type="button"
                  class="btn btn-quiet btn-icon mt-1 shrink-0 text-ink-3 hover:text-danger-text pointer-coarse:min-h-10 pointer-coarse:min-w-10"
                  aria-label="删除这一条说明"
                  onclick={() => removeMessage(i)}
                >
                  <Trash2 size={14} />
                </button>
              {/if}
            </div>
          {/each}
        </div>
      </div>

      {#if existing && logs.length}
        <div class="rounded-lg border border-line bg-bg/60 p-3">
          <p class="mb-2 text-xs font-medium text-ink-3">近期执行记录</p>
          <ul class="max-h-36 divide-y divide-line overflow-y-auto text-xs">
            {#each logs as log, __i (uniqueKey(log.id, __i))}
              <li class="flex items-start justify-between gap-2 py-1.5">
                <span class="min-w-0 flex-1 truncate text-ink-2">{log.content_preview || log.error || '维护记录'}</span>
                <span class="shrink-0 tabular-nums text-ink-3">{fullTime(log.created_at)}</span>
              </li>
            {/each}
          </ul>
        </div>
      {/if}

      {#if formError}
        <p class="rounded-lg border border-danger/30 bg-danger-soft/60 px-3 py-2 text-xs text-danger-text" role="alert">
          {formError}
        </p>
      {/if}

      {#if confirmAction && existing}
        <div class="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-warn/30 bg-warn-soft/50 px-3 py-2.5 text-xs">
          <span class="text-ink">
            {confirmAction === 'delete'
              ? '确认删除该帖的定时维护计划？此操作不可撤销。'
              : '确认现在立即执行一次维护回帖？会占用今日额度。'}
          </span>
          <div class="flex items-center gap-2">
            <button type="button" class="btn min-h-8 px-2.5 text-xs pointer-coarse:min-h-10" onclick={() => (confirmAction = null)}>
              取消
            </button>
            {#if confirmAction === 'delete'}
              <button
                type="button"
                class="btn btn-danger min-h-8 px-2.5 text-xs pointer-coarse:min-h-10"
                disabled={busy !== null}
                onclick={() => void removeTask()}
              >
                {busy === 'delete' ? '删除中…' : '确认删除'}
              </button>
            {:else}
              <button
                type="button"
                class="btn btn-primary min-h-8 px-2.5 text-xs pointer-coarse:min-h-10"
                disabled={busy !== null}
                onclick={() => void runNow()}
              >
                {busy === 'run' ? '执行中…' : '确认执行'}
              </button>
            {/if}
          </div>
        </div>
      {/if}

      <p class="flex items-center gap-1.5 text-xs text-ink-3">
        <span>仅支持本人或管辖吧内帖子；单帖间隔 ≥ 6 小时，每日最多 5 次</span>
        <InfoTip variant="warn" text="遇验证码、风控、删帖或禁言将自动暂停并提醒，绝不自动绕过。" label="合规与风控提醒" />
      </p>
    </div>
  {/if}

  {#snippet footer()}
    {#if existing}
      <button
        type="button"
        class="btn btn-quiet mr-auto gap-1 text-danger-text pointer-coarse:min-h-10"
        disabled={busy !== null}
        onclick={() => (confirmAction = 'delete')}
      >
        <Trash2 size={14} />删除计划
      </button>
      <button
        type="button"
        class="btn gap-1 pointer-coarse:min-h-10"
        disabled={busy !== null}
        onclick={() => (confirmAction = 'run')}
      >
        <Play size={14} />立即执行
      </button>
    {/if}
    <button type="button" class="btn pointer-coarse:min-h-10" onclick={onclose}>取消</button>
    <button
      type="button"
      class="btn btn-primary pointer-coarse:min-h-10"
      disabled={loading || busy !== null}
      onclick={() => void save()}
    >
      {busy === 'save' ? '保存中…' : existing ? '保存修改' : '启用计划'}
    </button>
  {/snippet}
</Modal>
