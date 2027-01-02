<script lang="ts">
  import Select from '$lib/components/ui/Select.svelte';
  import { uniqueKey } from '$lib/utils/dedupe';
  import ShieldCheck from 'lucide-svelte/icons/shield-check';
  import Trash2 from 'lucide-svelte/icons/trash-2';
  import Undo2 from 'lucide-svelte/icons/undo-2';
  import UserPlus from 'lucide-svelte/icons/user-plus';
  import { api, errorText } from '$lib/api';
  import { formatActionError } from '$lib/utils/error';
  import { data, type WhitelistEntry } from '$lib/stores/data.svelte';
  import { events } from '$lib/stores/events';
  import { Resource } from '$lib/stores/resource.svelte';
  import { swrCache } from '$lib/stores/swr-cache';
  import { ui } from '$lib/stores/ui.svelte';
  import { workspace } from '$lib/stores/workspace.svelte';
  import type { AuditEvent, LoopBanTask, UserLocalNote } from '$lib/types';
  import { displayName, forumTitle, fullTimeBeijing } from '$lib/utils/format';
  import { auditActor, formatAuditEvent } from '$lib/utils/labels';
  import Avatar from '../ui/Avatar.svelte';
  import Badge from '../ui/Badge.svelte';
  import Segmented from '../ui/Segmented.svelte';
  import State from '../ui/State.svelte';
  import Section from './Section.svelte';

  const logs = new Resource<AuditEvent[]>(
    () => api.auditLogs(200),
    [],
    (value) => {
      swrCache.setAuditLogs(value, swrCache.scope);
    },
  );
  logs.prime(swrCache.getAuditLogs());
  let mode = $state<'logs' | 'whitelist'>('logs');
  let actor = $state('');
  let busyKey = $state<string | null>(null);

  // 保护名单新增输入
  let addQuery = $state('');
  let addBusy = $state(false);

  $effect(() => {
    void logs.load();
    data.loops.ensure();
    let timer: ReturnType<typeof setTimeout>;
    // 批量处置时事件很密，合并刷新
    const off = events.on('audit_recorded', () => {
      clearTimeout(timer);
      timer = setTimeout(() => void logs.load(), 800);
    });
    return () => {
      off();
      clearTimeout(timer);
    };
  });

  const list = $derived(actor ? logs.value.filter((l) => l.actor === actor) : logs.value);

  /** 合并持久化索引与当前会话里编辑过的备注 */
  const whitelistItems = $derived.by((): WhitelistEntry[] => {
    // eslint-disable-next-line svelte/prefer-svelte-reactivity -- local merge Map inside $derived.by
    const map = new Map<string, WhitelistEntry>();
    for (const item of data.whitelist) {
      map.set(item.portrait, item);
    }
    for (const note of Object.values(data.notes)) {
      if (note.is_whitelisted) {
        const existing = map.get(note.portrait);
        const seed = data.getUserSeed(note.portrait);
        map.set(note.portrait, {
          portrait: note.portrait,
          name: existing?.name || seed?.nick_name || seed?.user_name || note.alias || note.portrait,
          avatar_url: existing?.avatar_url || seed?.avatar_url || '',
          alias: note.alias,
          memo: note.memo,
          color: note.color,
          updated_at: existing?.updated_at ?? Date.now(),
        });
      } else {
        map.delete(note.portrait);
      }
    }
    return [...map.values()].sort((a, b) => b.updated_at - a.updated_at);
  });

  /** 从审计目标中解析 fid 与用户/内容标识（支持 "fid:subject" 或 "fname:subject"） */
  function parseTarget(target: string): { fid: number | null; fname: string; subject: string } {
    const trimmed = target.trim();
    const sep = trimmed.indexOf(':');
    if (sep <= 0) return { fid: null, fname: '', subject: trimmed };
    const head = trimmed.slice(0, sep).trim();
    const subject = trimmed.slice(sep + 1).trim();
    const byId = /^\d+$/.test(head) ? data.forums.value.find((f) => String(f.fid) === head) : undefined;
    if (byId) return { fid: byId.fid, fname: byId.fname, subject };
    if (/^\d+$/.test(head)) return { fid: Number(head), fname: '', subject };
    const norm = head.replace(/吧$/, '');
    const byName = data.forums.value.find((f) => f.fname.replace(/吧$/, '') === norm);
    return { fid: byName?.fid ?? null, fname: byName?.fname ?? head, subject };
  }

  function findActiveLoop(log: AuditEvent): LoopBanTask | null {
    const { fid, subject } = parseTarget(log.target);
    const active = data.loops.value.filter((t) => t.status === 'active');
    if (!active.length) return null;
    if (subject) {
      const exact = active.find(
        (t) =>
          (fid === null || t.fid === fid) &&
          (t.portrait === subject ||
            t.nick_name === subject ||
            String(t.user_id) === subject ||
            t.id === subject),
      );
      if (exact) return exact;
    }
    return active.find((t) => t.id === log.target.trim()) ?? null;
  }

  type UndoSpec =
    | { kind: 'unblock'; label: string; fid: number; fname: string; subject: string }
    | { kind: 'blacklist'; label: string; fid: number; fname: string; subject: string }
    | { kind: 'loop'; label: string; task: LoopBanTask }
    | { kind: 'recycle'; label: string; fid: number; fname: string };

  function undoSpec(log: AuditEvent): UndoSpec | null {
    if (!log.ok) return null;
    const action = log.action;
    if (action === 'block_user' || action === 'block') {
      const { fid, fname, subject } = parseTarget(log.target);
      if (fid && subject) return { kind: 'unblock', label: '撤销封禁', fid, fname, subject };
      return null;
    }
    if (action === 'add_blacklist' || action === 'blacklist_add') {
      const { fid, fname, subject } = parseTarget(log.target);
      if (fid && subject) return { kind: 'blacklist', label: '移出黑名单', fid, fname, subject };
      return null;
    }
    if (action === 'create_loop_ban' || action === 'add_loop_ban' || action === 'loop_ban_create') {
      const task = findActiveLoop(log);
      if (task) return { kind: 'loop', label: '暂停循封', task };
      return null;
    }
    if (action === 'delete_thread' || action === 'delete_post') {
      const parsed = parseTarget(log.target);
      const forum =
        (parsed.fid ? data.forum(parsed.fid) : undefined) ??
        data.managed.find((f) => log.detail.includes(f.fname)) ??
        (data.managed.length === 1 ? data.managed[0] : undefined);
      if (forum) return { kind: 'recycle', label: '去回收站', fid: forum.fid, fname: forum.fname };
      return null;
    }
    return null;
  }

  async function runUndo(log: AuditEvent, spec: UndoSpec) {
    if (busyKey) return;
    const key = String(log.id);
    if (spec.kind === 'recycle') {
      workspace.openForum(spec.fid, spec.fname, 'more');
      return;
    }
    if (spec.kind === 'loop') {
      const { ok } = await ui.ask({
        title: `暂停在${forumTitle(spec.task.fname)}的循环封禁？`,
        body: `目标：${spec.task.nick_name || spec.task.portrait}`,
        okLabel: '暂停循封',
      });
      if (!ok) return;
      busyKey = key;
      try {
        await api.updateLoopBan(spec.task.id, { status: 'paused' });
        ui.toast('已暂停循环封禁', 'success');
        void data.loops.load();
        void logs.load();
      } catch (e) {
        ui.toast(errorText(e), 'danger');
      } finally {
        busyKey = null;
      }
      return;
    }
    if (spec.kind === 'blacklist') {
      const forumLabel = spec.fname ? forumTitle(spec.fname) : '本吧';
      const { ok } = await ui.ask({
        title: `将「${spec.subject}」移出${forumLabel}黑名单？`,
        body: '移出后该用户可恢复在本吧的正常互动权限。',
        okLabel: '移出黑名单',
      });
      if (!ok) return;
      busyKey = key;
      try {
        await api.removeForumBlacklist(spec.fid, {
          target: spec.subject,
          portrait: spec.subject.startsWith('tb.') ? spec.subject : null,
          user_id: /^\d+$/.test(spec.subject) ? Number(spec.subject) : null,
        });
        ui.toast(`已移出${forumLabel}黑名单`, 'success');
        void logs.load();
      } catch (e) {
        ui.toast(errorText(e), 'danger');
      } finally {
        busyKey = null;
      }
      return;
    }
    if (spec.kind === 'unblock') {
      const forumLabel = spec.fname ? forumTitle(spec.fname) : '该贴吧';
      const { ok } = await ui.ask({
        title: `撤销在${forumLabel}的封禁？`,
        body: `目标：${spec.subject}`,
        okLabel: '撤销封禁',
      });
      if (!ok) return;
      busyKey = key;
      try {
        let portrait = spec.subject.startsWith('tb.') ? spec.subject : '';
        let userId = /^\d+$/.test(spec.subject) ? Number(spec.subject) : 0;
        if (!portrait || !userId) {
          const card = await api.resolveUser(spec.subject).catch(() => null);
          if (card) {
            portrait = card.portrait || portrait;
            userId = card.user_id || userId;
          }
        }
        await api.unblock({
          account_id: null,
          fid: spec.fid,
          user_id: userId,
          portrait,
        });
        ui.toast(`已撤销在${forumLabel}的封禁`, 'success');
        void logs.load();
      } catch (e) {
        ui.toast(errorText(e), 'danger');
      } finally {
        busyKey = null;
      }
    }
  }

  async function addWhitelist(event: SubmitEvent) {
    event.preventDefault();
    const query = addQuery.trim();
    if (!query || addBusy) return;
    addBusy = true;
    try {
      const card = await api.resolveUser(query);
      const base: UserLocalNote = card.local_note ??
        data.notes[card.portrait] ?? {
          portrait: card.portrait,
          alias: '',
          tags: [],
          memo: '',
          color: 'gray',
          is_whitelisted: false,
          violation_count: 0,
          updated_at: new Date().toISOString(),
        };
      await data.saveNote(
        { ...base, is_whitelisted: true },
        { name: displayName(card), avatar_url: card.avatar_url },
      );
      addQuery = '';
      ui.toast(`已将「${displayName(card)}」加入保护名单`, 'success');
    } catch (e) {
      ui.toast(formatActionError('加入保护名单失败', e), 'danger');
    } finally {
      addBusy = false;
    }
  }

  async function removeWhitelist(entry: WhitelistEntry) {
    if (busyKey) return;
    const { ok } = await ui.ask({
      title: `将「${entry.name}」移出保护名单？`,
      body: '移出后将不再自动跳过该用户的巡检或封禁操作。',
      okLabel: '移出',
      danger: true,
    });
    if (!ok) return;
    busyKey = `wl:${entry.portrait}`;
    try {
      const existing = data.notes[entry.portrait];
      await data.saveNote({
        portrait: entry.portrait,
        alias: existing?.alias ?? entry.alias,
        tags: existing?.tags ?? [],
        memo: existing?.memo ?? entry.memo,
        color: existing?.color ?? 'gray',
        is_whitelisted: false,
        violation_count: existing?.violation_count ?? 0,
        updated_at: new Date().toISOString(),
      });
      ui.toast(`已将「${entry.name}」移出保护名单`, 'success');
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      busyKey = null;
    }
  }
</script>

<Section title="操作记录与保护名单">
  {#snippet action()}
    <Segmented
      bind:value={mode}
      label="记录与保护切换"
      options={[
        { value: 'logs', label: '操作记录' },
        {
          value: 'whitelist',
          label: whitelistItems.length > 0 ? `保护名单 (${whitelistItems.length})` : '保护名单',
        },
      ]}
    />
  {/snippet}

  {#if mode === 'logs'}
    <div class="mb-3 flex flex-wrap items-center justify-between gap-2">
      <Select
        class="h-8 w-auto min-w-28 text-xs"
        bind:value={actor}
        ariaLabel="按来源筛选"
        title="按来源筛选"
        options={[
          { value: '', label: '全部来源' },
          { value: 'user', label: '手动操作' },
          { value: 'patrol', label: '自动巡检' },
          { value: 'assistant', label: '贴吧助手' },
          { value: 'system', label: '自动任务' },
        ]}
      />
    </div>

    {#if logs.error}
      <State compact title="记录加载失败" text={logs.error} retry={() => void logs.load()} />
    {:else if logs.loading && !logs.loaded}
      <State loading compact />
    {:else}
      <ul class="card divide-y divide-line">
        {#each list as log, __i (uniqueKey(log.id, __i))}
          {const formatted = $derived(formatAuditEvent(log.action, log.target, data.forums.value, data.accounts.value))}
          {const actorAcc = $derived(data.accounts.value.find((a) => a.id === log.actor))}
          {const spec = $derived(undoSpec(log))}
          <li class="space-y-1.5 px-4 py-2.5 text-sm">
            <div class="flex flex-col gap-1.5 sm:flex-row sm:items-center sm:gap-2">
              <div class="flex min-w-0 flex-1 items-center gap-2">
                <Badge>{auditActor[log.actor] ?? (actorAcc ? displayName(actorAcc) : log.actor)}</Badge>
                <span class="min-w-0 flex-1 break-words sm:truncate">
                  {#if formatted.forumLabel}
                    <span class="font-medium text-ink">{formatted.forumLabel}</span>
                    <span class="mx-1 text-ink-3">·</span>
                  {/if}
                  <span class="text-ink-2">{formatted.text}</span>
                </span>
                {#if !log.ok}<Badge tone="danger">失败</Badge>{/if}
              </div>
              <div class="flex shrink-0 items-center justify-between gap-2 sm:justify-end">
                <time class="text-xs text-ink-3 tabular-nums sm:order-2">{fullTimeBeijing(log.created_at)}</time>
                {#if spec}
                  <button
                    type="button"
                    class="btn btn-quiet h-7 shrink-0 gap-1 px-2 text-xs text-accent-text pointer-coarse:min-h-8 sm:order-1"
                    disabled={busyKey === String(log.id)}
                    onclick={() => void runUndo(log, spec)}
                  >
                    <Undo2 size={12} />{busyKey === String(log.id) ? '处理中…' : spec.label}
                  </button>
                {/if}
              </div>
            </div>
            {#if log.detail}<p class="read text-xs text-ink-3">{log.detail}</p>{/if}
          </li>
        {:else}
          <li><State compact text="暂无记录" /></li>
        {/each}
      </ul>
    {/if}
  {:else}
    <form class="card mb-3 flex flex-wrap items-center gap-2 p-3" onsubmit={addWhitelist}>
      <input
        class="field h-9 min-w-48 flex-1 text-sm"
        bind:value={addQuery}
        placeholder="输入昵称、贴吧号或主页标识加入保护名单…"
        aria-label="添加保护名单用户"
      />
      <button type="submit" class="btn btn-primary h-9 gap-1.5 px-3 text-xs" disabled={addBusy || !addQuery.trim()}>
        <UserPlus size={14} />{addBusy ? '查找中…' : '加入保护名单'}
      </button>
    </form>

    {#if whitelistItems.length}
      <ul class="card divide-y divide-line">
        {#each whitelistItems as entry, __i (uniqueKey(entry.portrait, __i))}
          <li class="flex items-center gap-3 px-4 py-2.5 text-sm">
            <button
              type="button"
              class="flex min-w-0 flex-1 items-center gap-2.5 text-left"
              onclick={() => {
                data.seedUser({
                  portrait: entry.portrait,
                  nick_name: entry.name,
                  avatar_url: entry.avatar_url,
                });
                ui.openProfile(entry.portrait);
              }}
            >
              <Avatar src={entry.avatar_url} name={entry.name} size={32} />
              <span class="min-w-0 flex-1">
                <span class="flex items-center gap-1.5">
                  <span class="truncate font-medium text-ink">{entry.name}</span>
                  <Badge tone="success">白名单</Badge>
                </span>
                {#if entry.alias || entry.memo}
                  <span class="block truncate text-xs text-ink-3">{[entry.alias, entry.memo].filter(Boolean).join(' · ')}</span>
                {/if}
              </span>
            </button>
            <button
              type="button"
              class="btn btn-quiet h-8 shrink-0 gap-1 px-2.5 text-xs text-danger-text pointer-coarse:min-h-9"
              disabled={busyKey === `wl:${entry.portrait}`}
              onclick={() => void removeWhitelist(entry)}
            >
              <Trash2 size={13} />移出
            </button>
          </li>
        {/each}
      </ul>
    {:else}
      <div class="card py-8 text-center">
        <ShieldCheck size={28} class="mx-auto text-ink-3/60" />
        <p class="mt-2 text-sm text-ink-2">暂无保护名单</p>
      </div>
    {/if}
  {/if}
</Section>
