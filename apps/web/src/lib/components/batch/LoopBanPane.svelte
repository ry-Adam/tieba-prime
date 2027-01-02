<script lang="ts">
  import Select from '$lib/components/ui/Select.svelte';
  import Ellipsis from 'lucide-svelte/icons/ellipsis';
  import { uniqueKey } from '$lib/utils/dedupe';
  import Pause from 'lucide-svelte/icons/pause';
  import Pencil from 'lucide-svelte/icons/pencil';
  import Play from 'lucide-svelte/icons/play';
  import Plus from 'lucide-svelte/icons/plus';
  import Trash2 from 'lucide-svelte/icons/trash-2';
  import Zap from 'lucide-svelte/icons/zap';
  import { api, errorText } from '$lib/api';
  import { data } from '$lib/stores/data.svelte';
  import { upsert } from '$lib/stores/resource.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import type { LoopBanTask } from '$lib/types';
  import { countdown, forumTitle, fullTime } from '$lib/utils/format';
  import { loopStatus } from '$lib/utils/labels';
  import Badge from '../ui/Badge.svelte';
  import BanReasonField from '../ui/BanReasonField.svelte';
  import DaysPicker from '../ui/DaysPicker.svelte';
  import Field from '../ui/Field.svelte';
  import { openMenu } from '../ui/Menu.svelte';
  import Modal from '../ui/Modal.svelte';
  import State from '../ui/State.svelte';

  interface Draft {
    id: string | null;
    fid: number;
    target: string;
    /** 从别处带来的昵称；若已有 portrait 则无需再填「封谁」 */
    name?: string;
    hasPortrait?: boolean;
    day: number;
    interval: number | null;
    rounds: number | null;
    reason: string;
    immediate: boolean;
  }
  let draft = $state<Draft | null>(null);
  let busy = $state<string | null>(null);
  let now = $state(Date.now());

  // 从封禁名单「转为循环封禁」过来时直接打开填好的表单
  $effect(() => {
    const from = ui.loopDraft;
    if (!from) return;
    ui.loopDraft = null;
    const portrait = (from.portrait || '').trim();
    const fallbackTarget = (from.userName || (from.userId && from.userId > 0 ? String(from.userId) : '') || '').trim();
    draft = {
      ...blank(),
      fid: from.fid,
      target: portrait || fallbackTarget,
      name: from.name,
      hasPortrait: Boolean(portrait),
      immediate: false,
    };
  });

  $effect(() => data.loops.ensure());
  $effect(() => {
    const timer = setInterval(() => (now = Date.now()), 30_000);
    return () => clearInterval(timer);
  });
  const tasks = $derived(data.loops.value.toSorted(
      (a, b) => Number(b.status === 'active') - Number(a.status === 'active') || a.next_run_at.localeCompare(b.next_run_at),
    ));

  async function run(id: string, action: () => Promise<LoopBanTask>, done: string, reseal = false): Promise<boolean> {
    if (busy !== null) return false;
    busy = id;
    const rounds = data.loops.value.find((t) => t.id === id)?.executed_rounds ?? 0;
    try {
      const task = await action();
      data.loops.value = upsert(data.loops.value, task);
      // 请求成功不代表封上了：续封次数没涨或带回失败原因时要照实说
      const missed = reseal && (task.status === 'error_paused' || !!task.last_error || (id !== 'new' && task.executed_rounds <= rounds));
      const retry = scheduledRetry(task);
      if (missed && retry) ui.toast(retry);
      else if (missed) ui.toast(`封禁失败${task.last_error ? `：${task.last_error}` : '，请稍后重试'}`, 'danger');
      else ui.toast(done, 'success');
      return true;
    } catch (e) {
      ui.toast(errorText(e), 'danger');
      return false;
    } finally {
      busy = null;
    }
  }

  function scheduledRetry(task: LoopBanTask): string | null {
    const note = task.last_error;
    return task.status === 'active' && (note?.startsWith('目标当前仍在封禁中') || note?.startsWith('读取封禁名单失败'))
      ? note
      : null;
  }

  async function runNow(task: LoopBanTask, resume = false) {
    if (busy !== null) return;
    const { ok } = await ui.ask({
      title: `立即在${forumTitle(task.fname)}续封 ${task.nick_name} ${task.day} 天？`,
      body: resume ? '将恢复自动续期，并立刻向贴吧发起一次封禁请求。' : '将立刻向贴吧发起一次封禁请求。',
      okLabel: resume ? '继续续期' : '立即续封',
      danger: true,
    });
    if (!ok || busy !== null) return;
    const saved = await run(task.id, () => api.runLoopBan(task.id), '已续封', true);
    if (resume && !saved) void data.loops.load();
  }

  async function remove(task: LoopBanTask, unblocked = false) {
    if (busy !== null) return;
    const { ok } = await ui.ask({
      title: `删除 ${task.nick_name} 的循环封禁？`,
      body: unblocked ? '删除后将停止此任务的自动续封。' : '以后不再自动续封。当前这次封禁仍会持续到期满。',
      okLabel: unblocked ? '不再续期' : '删除',
      danger: true,
    });
    if (!ok || busy !== null) return;
    busy = task.id;
    try {
      await api.deleteLoopBan(task.id);
      data.loops.value = data.loops.value.filter((t) => t.id !== task.id);
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      busy = null;
    }
  }

  async function save() {
    if (!draft || busy !== null) return;
    const { id, fid, target, day, interval, rounds, reason, immediate } = draft;
    if (interval !== null && (!Number.isFinite(interval) || interval < 1)) {
      ui.toast('续封间隔需至少 1 小时，留空表示自动', 'danger');
      return;
    }
    if (rounds !== null && (!Number.isFinite(rounds) || rounds < 1)) {
      ui.toast('最多续封次数需至少为 1，留空表示不限', 'danger');
      return;
    }
    const normalizedInterval = interval === null ? null : Math.trunc(interval);
    const normalizedRounds = rounds === null ? null : Math.trunc(rounds);
    if (!id && immediate) {
      const { ok: confirmed } = await ui.ask({
        title: `创建循封并立即封禁 ${day} 天？`,
        body: `将在「${forumTitle(data.forum(fid)?.fname ?? '')}」立刻对目标执行一次封禁。`,
        okLabel: '创建并立即封禁',
        danger: true,
      });
      if (!confirmed || busy !== null) return;
    }
    const ok = await run(
      id ?? 'new',
      () =>
        id
          ? api.updateLoopBan(id, {
              day,
              ...(normalizedInterval !== null ? { interval_hours: normalizedInterval } : {}),
              reason,
              total_rounds: normalizedRounds,
            })
          : api.createLoopBan({
              account_id: null,
              fid,
              target: target.trim(),
              day,
              interval_hours: normalizedInterval,
              reason,
              total_rounds: normalizedRounds,
              run_immediately: immediate,
            }),
      id ? '已更新' : '已加入循环封禁',
      !id && immediate,
    );
    if (ok) draft = null;
  }

  const blank = (): Draft => ({ id: null, fid: data.managed[0]?.fid ?? 0, target: '', day: 10, interval: null, rounds: null, reason: '', immediate: false });
  const create = () => (draft = blank());
  const edit = (t: LoopBanTask) =>
    (draft = { id: t.id, fid: t.fid, target: t.nick_name, day: t.day, interval: t.interval_hours, rounds: t.total_rounds, reason: t.reason, immediate: false });
</script>

<div class="mb-4 flex justify-end">
  <button class="btn" disabled={!data.managed.length} onclick={create}><Plus size={14} />添加循封</button>
</div>
{#if !data.loops.loaded}
  {#if data.loops.error}<State title="循封名单加载失败" text={data.loops.error} retry={() => data.loops.load()} />{:else}<State loading />{/if}
{:else if !tasks.length}
  <div class="card flex min-h-[220px] items-center justify-center p-6">
    <State compact title="暂无循环封禁任务" />
  </div>
{:else}
  <ul class="card divide-y divide-line overflow-hidden">
    {#each tasks as task, __i (uniqueKey(task.id, __i))}
      {const running = $derived(task.status === 'active')}
      {const unblocked = $derived(task.status === 'paused' && task.last_error?.includes('解除封禁'))}
      {const retry = $derived(scheduledRetry(task))}
      <li class="flex flex-wrap items-center gap-3 px-4 py-3">
        <div class="min-w-0 flex-1">
          <div class="flex items-center gap-2">
            <button
              class="truncate font-medium hover:text-accent-text"
              onclick={() => {
                data.seedUser({ portrait: task.portrait, nick_name: task.nick_name });
                ui.openProfile(task.portrait);
              }}>{task.nick_name}</button
            >
            <Badge tone={loopStatus[task.status].tone}>{loopStatus[task.status].label}</Badge>
          </div>
          <p class="truncate text-sm text-ink-3 tabular-nums">{forumTitle(task.fname)} · 每次 {task.day} 天 · 已续 {task.executed_rounds}{task.total_rounds ? ` / ${task.total_rounds}` : ''} 次{task.reason ? ` · ${task.reason}` : ''}</p>
          {#if retry}
            <p class="text-xs text-ink-3">{retry}</p>
          {:else if task.last_error && !unblocked}
            <p class="text-xs text-danger-text">上次失败：{task.last_error}</p>
          {/if}
        </div>
        {#if running}
          <div class="shrink-0 text-right text-sm" title={fullTime(task.next_run_at)}>
            <span class="block text-xs text-ink-3">下次续封</span><span class="tabular-nums">{countdown(task.next_run_at, now)}</span>
          </div>
        {/if}
        <button
          class="btn btn-quiet btn-icon"
          aria-label="对 {task.nick_name} 的更多操作"
          disabled={busy === task.id}
          onclick={(e) =>
            openMenu(e, [
              ...(task.status === 'completed' || unblocked
                ? []
                : [
                    running
                      ? { label: '暂停', icon: Pause, run: () => void run(task.id, () => api.updateLoopBan(task.id, { status: 'paused' }), '已暂停') }
                      : { label: '恢复', icon: Play, run: () => void run(task.id, () => api.updateLoopBan(task.id, { status: 'active' }), '已恢复') },
                  ]),
              ...(unblocked ? [] : [{ label: '立即续封一次', icon: Zap, run: () => void runNow(task) }]),
              { label: '修改', icon: Pencil, run: () => edit(task) },
              ...(unblocked ? [] : [{ label: '删除', icon: Trash2, danger: true, separated: true, run: () => void remove(task) }]),
            ])}><Ellipsis size={16} /></button
        >
        {#if unblocked}
          <div class="flex w-full flex-wrap items-center justify-between gap-2 rounded-lg border border-warn/30 bg-warn-soft/50 px-3 py-2">
            <p class="text-sm text-warn-text">已被解除封禁，自动续期已暂停</p>
            <div class="flex flex-wrap gap-2">
              <button class="btn" disabled={busy !== null} onclick={() => runNow(task, true)}>继续续期</button>
              <button class="btn btn-quiet" disabled={busy !== null} onclick={() => remove(task, true)}>不再续期</button>
            </div>
          </div>
        {/if}
      </li>
    {/each}
  </ul>
{/if}

{#if draft}
  {const d = $derived(draft)}
  <Modal title={d.id ? '修改循环封禁' : '添加循环封禁'} width={480} locked={busy !== null} onclose={() => (draft = null)}>
    <div class="flex flex-col gap-4">
      {#if d.id}<p class="text-ink-2">{d.target}，{forumTitle(data.forum(d.fid)?.fname ?? '')}</p>
      {:else}
        {#if d.name && d.hasPortrait}
          <p class="text-ink-2">把 {d.name} 转为循环封禁，当前这次封禁快到期时自动续上</p>
        {:else}
          {#if d.name && !d.hasPortrait}
            <p class="text-xs text-warn-text">「{d.name}」的封禁记录未附带 portrait，请核对下方用户名或 ID 后提交。</p>
          {/if}
          <Field label="封谁"><input class="field" bind:value={d.target} placeholder="贴吧号、用户名、主页链接或分享口令" /></Field>
        {/if}
        <Field label="在哪个吧">
          <Select
            class="w-full"
            title="选择贴吧"
            bind:value={d.fid}
            options={data.managed.map((f) => ({ value: f.fid, label: forumTitle(f.fname) }))}
          />
        </Field>
      {/if}
      <Field label="每次封几天" group><DaysPicker bind:value={d.day} /></Field>
      <div class="grid grid-cols-2 gap-3">
        <Field label="隔多少小时续一次" hint="留空会在到期前自动续"><input class="field" type="number" min="1" bind:value={d.interval} placeholder="自动" /></Field>
        <Field label="最多续几次"><input class="field" type="number" min="1" bind:value={d.rounds} placeholder="不限" /></Field>
      </div>
      <BanReasonField bind:value={d.reason} label="封禁理由" disabled={busy !== null} testId="loop-ban-reason" />
      {#if !d.id}
        <label class="flex min-h-9 cursor-pointer items-center gap-2.5 text-sm">
          <input
            type="checkbox"
            aria-label="现在先封一次"
            checked={draft.immediate}
            onchange={(e) => {
              if (draft) draft.immediate = e.currentTarget.checked;
            }}
          />
          <span>现在先封一次</span>
        </label>
      {/if}
    </div>
    {#snippet footer()}
      <button class="btn" disabled={busy !== null} onclick={() => (draft = null)}>取消</button>
      <button class="btn btn-primary" disabled={busy !== null || !d.target.trim() || !d.fid} onclick={save}>{busy ? '正在保存…' : d.id ? '保存' : '开始循封'}</button>
    {/snippet}
  </Modal>
{/if}
