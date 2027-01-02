<script lang="ts">
  import Select from '$lib/components/ui/Select.svelte';
  import Plus from 'lucide-svelte/icons/plus';
  import { uniqueKey } from '$lib/utils/dedupe';
  import { openWebUrl } from '$lib/actions';
  import { api, errorText, type NotificationDelivery } from '$lib/api';
  import { data } from '$lib/stores/data.svelte';
  import { upsert } from '$lib/stores/resource.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import type { JsonValue, NotificationChannel, NotificationChannelType, NotificationEventType, NotificationRoute } from '$lib/types';
  import { forumTitle, fullTime, newId, timeAgo } from '$lib/utils/format';
  import { channelTypes, notifyEvent } from '$lib/utils/labels';
  import Badge from '../ui/Badge.svelte';
  import Field from '../ui/Field.svelte';
  import Modal from '../ui/Modal.svelte';
  import State from '../ui/State.svelte';
  import Switch from '../ui/Switch.svelte';
  import Section from './Section.svelte';

  let channel = $state<{ id: string; name: string; type: NotificationChannelType; enabled: boolean; values: Record<string, string>; existing: boolean } | null>(null);
  let route = $state<NotificationRoute | null>(null);
  let quiet = $state(false);
  let busy = $state<string | null>(null);
  let deliveries = $state<NotificationDelivery[]>([]);
  let deliveriesLoaded = $state(false);

  async function loadDeliveries() {
    try {
      const r = await api.notificationDeliveries(30);
      deliveries = r.items;
      deliveriesLoaded = true;
    } catch {
      deliveriesLoaded = true;
    }
  }

  async function retryDelivery(item: NotificationDelivery) {
    busy = `retry:${item.id}`;
    try {
      await api.retryNotificationDelivery(item.id);
      ui.toast(`已重新发送：${item.title}`, 'success');
      await loadDeliveries();
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      busy = null;
    }
  }

  const deliveryMeta = (status: string): { label: string; tone: string; failed: boolean } => {
    const s = status.toLowerCase();
    if (s === 'sent' || s === 'delivered' || s === 'ok' || s === 'success') {
      return { label: '已送达', tone: 'success', failed: false };
    }
    if (s === 'failed' || s === 'error') {
      return { label: '发送失败', tone: 'danger', failed: true };
    }
    if (s === 'pending' || s === 'retrying' || s === 'queued') {
      return { label: '发送中', tone: 'warn', failed: false };
    }
    return { label: status || '未知', tone: 'neutral', failed: false };
  };

  $effect(() => {
    data.channels.ensure();
    data.routes.ensure();
    void loadDeliveries();
  });
  const TYPES = Object.entries(channelTypes) as Array<[NotificationChannelType, (typeof channelTypes)[NotificationChannelType]]>;
  const EVENTS = Object.entries(notifyEvent) as Array<[NotificationEventType, string]>;
  const WINDOWS = [{ value: 0, label: '立即发送' }, { value: 60, label: '合并 1 分钟内的' }, { value: 300, label: '合并 5 分钟内的' }, { value: 1800, label: '合并半小时内的' }];
  const toggle = <T,>(list: T[], value: T): T[] => (list.includes(value) ? list.filter((v) => v !== value) : [...list, value]);
  const configOf = (value: JsonValue): Record<string, string> =>
    typeof value === 'object' && value && !Array.isArray(value)
      ? Object.fromEntries(Object.entries(value).map(([k, v]) => [k, typeof v === 'string' ? v : v === null || v === undefined ? '' : String(v)]))
      : {};
  const missing = $derived(channel ? channelTypes[channel.type].fields.some((f) => !f.optional && f.type !== 'boolean' && !channel?.values[f.key]?.trim() && !(channel?.existing && f.hidden)) : true);

  /** 服务端不回传密钥，只带回公开字段；请求里缺少的密钥表示沿用已保存的 */
  function publicValues(c: NotificationChannel): Record<string, string> {
    const values = configOf(c.config);
    return Object.fromEntries(channelTypes[c.channel_type].fields.flatMap((f) => (!f.hidden && values[f.key] ? [[f.key, values[f.key]]] : [])));
  }
  /** 表单里都是文字，按字段类型还原成数字或是否 */
  function toConfig(type: NotificationChannelType, values: Record<string, string>): { [key: string]: JsonValue } {
    return Object.fromEntries(
      channelTypes[type].fields.flatMap((f): Array<[string, JsonValue]> => {
        const text = values[f.key]?.trim();
        if (f.type === 'boolean') return [[f.key, text === 'true']];
        if (!text) return [];
        return [[f.key, f.type === 'number' ? Number(text) : text]];
      }),
    );
  }
  function editChannel(c: NotificationChannel) {
    channel = { id: c.id, name: c.name, type: c.channel_type, enabled: c.enabled, values: publicValues(c), existing: true };
  }
  async function storeChannel(body: NotificationChannel): Promise<boolean> {
    busy = body.id;
    try {
      data.channels.value = upsert(data.channels.value, await api.saveChannel(body));
      return true;
    } catch (e) {
      ui.toast(errorText(e), 'danger');
      return false;
    } finally {
      busy = null;
    }
  }
  async function saveChannel() {
    if (!channel) return;
    const c = channel;
    const ok = await storeChannel({ id: c.id, name: c.name.trim() || channelTypes[c.type].label, channel_type: c.type, enabled: c.enabled, config: toConfig(c.type, c.values), updated_at: new Date().toISOString() });
    if (!ok) return;
    channel = null;
    void test(c.id);
  }
  async function test(id: string) {
    busy = `test:${id}`;
    try {
      const r = await api.testChannel(id);
      ui.toast(r.ok ? '测试消息已发出，请查收' : `没有发出去：${r.message}`, r.ok ? 'success' : 'danger');
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      busy = null;
    }
  }
  async function storeRoute(body: NotificationRoute): Promise<void> {
    busy = body.id;
    try {
      data.routes.value = upsert(data.routes.value, await api.saveRoute(body));
      route = null;
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      busy = null;
    }
  }
  async function remove(kind: 'channel' | 'route', id: string, name: string) {
    const { ok } = await ui.ask({ title: `删除「${name}」？`, okLabel: '删除', danger: true });
    if (!ok) return;
    try {
      if (kind === 'channel') {
        await api.deleteChannel(id);
        data.channels.value = data.channels.value.filter((c) => c.id !== id);
        channel = null;
      } else {
        await api.deleteRoute(id);
        data.routes.value = data.routes.value.filter((r) => r.id !== id);
        route = null;
      }
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    }
  }
  function openRoute(value?: NotificationRoute) {
    route = value
      ? $state.snapshot(value)
      : { id: newId(), name: '', enabled: true, event_types: ['review_pending', 'loop_ban_failed', 'account_expired'], forum_fids: [], channel_ids: data.channels.value.map((c) => c.id), aggregate_window_secs: 60, quiet_hours_start: null, quiet_hours_end: null, sound_enabled: true };
    quiet = !!(route.quiet_hours_start && route.quiet_hours_end);
  }
  function setQuiet(on: boolean) {
    quiet = on;
    if (route) Object.assign(route, on ? { quiet_hours_start: '23:00', quiet_hours_end: '07:30' } : { quiet_hours_start: null, quiet_hours_end: null });
  }
  const routeSummary = (r: NotificationRoute) =>
    `${r.event_types.map((e) => notifyEvent[e]).join('、') || '没有选择事件'} → ${r.channel_ids.map((id) => data.channels.value.find((c) => c.id === id)?.name).filter(Boolean).join('、') || '没有选择渠道'}`;
</script>

<Section title="提醒渠道">
  {#snippet action()}<button class="btn" onclick={() => (channel = { id: newId(), name: '', type: 'desktop_native', enabled: true, values: {}, existing: false })}><Plus size={14} />添加渠道</button>{/snippet}
  {#if data.channels.error && !data.channels.value.length}<State compact text={data.channels.error} retry={() => data.channels.load()} />
  {:else if !data.channels.loaded}<State compact loading />{:else}
    <ul class="card divide-y divide-line">
      {#each data.channels.value as c, __i (uniqueKey(c.id, __i))}
        <li class="flex items-center gap-3 px-4 py-3">
          <button class="min-w-0 flex-1 text-left {c.enabled ? '' : 'opacity-60'}" onclick={() => editChannel(c)}><span class="block truncate font-medium">{c.name}</span><span class="block text-sm text-ink-3">{channelTypes[c.channel_type].label}</span></button>
          <button class="btn btn-quiet" disabled={busy === `test:${c.id}`} onclick={() => test(c.id)}>{busy === `test:${c.id}` ? '发送中…' : '发送测试'}</button>
          <Switch checked={c.enabled} disabled={busy === `ch:${c.id}`} label="启用 {c.name}" onchange={(enabled) => {
            if (busy === `ch:${c.id}`) return;
            busy = `ch:${c.id}`;
            void storeChannel({ ...$state.snapshot(c), config: toConfig(c.channel_type, publicValues(c)), enabled }).finally(() => { if (busy === `ch:${c.id}`) busy = null; });
          }} />
        </li>
      {:else}<li><State compact text="暂无提醒渠道" /></li>{/each}
    </ul>
  {/if}
</Section>

<Section title="提醒规则">
  {#snippet action()}<button class="btn" disabled={!data.channels.value.length} onclick={() => openRoute()}><Plus size={14} />添加规则</button>{/snippet}
  <ul class="card divide-y divide-line">
    {#each data.routes.value as r, __i (uniqueKey(r.id, __i))}
      <li class="flex items-center gap-3 px-4 py-3">
        <button class="min-w-0 flex-1 text-left {r.enabled ? '' : 'opacity-60'}" onclick={() => openRoute(r)}>
          <span class="block truncate font-medium">{r.name}</span><span class="line-clamp-2 text-sm text-ink-3">{routeSummary(r)}</span>
          {#if r.quiet_hours_start}<span class="block text-xs text-ink-3">免打扰 {r.quiet_hours_start} 到 {r.quiet_hours_end}</span>{/if}
        </button>
        <Switch checked={r.enabled} disabled={busy === `rt:${r.id}`} label="启用 {r.name}" onchange={(enabled) => {
          if (busy === `rt:${r.id}`) return;
          busy = `rt:${r.id}`;
          void storeRoute({ ...$state.snapshot(r), enabled }).finally(() => { if (busy === `rt:${r.id}`) busy = null; });
        }} />
      </li>
    {:else}<li><State compact text={data.channels.value.length ? '暂无提醒规则' : '请先添加提醒渠道'} /></li>{/each}
  </ul>
</Section>

<Section title="最近推送记录">
  {#if !deliveriesLoaded}
    <State compact loading />
  {:else if !deliveries.length}
    <div class="card"><State compact text="暂无推送记录" /></div>
  {:else}
    <ul class="card divide-y divide-line">
      {#each deliveries as item, __i (uniqueKey(item.id, __i))}
        {const meta = $derived(deliveryMeta(item.status))}
        <li class="flex items-start gap-3 px-4 py-3">
          <div class="min-w-0 flex-1">
            <div class="flex flex-wrap items-center gap-2">
              <span class="truncate font-medium">{item.title || '提醒消息'}</span>
              <Badge tone={meta.tone}>{meta.label}</Badge>
              {#if item.attempts > 1}<span class="text-xs text-ink-3 tabular-nums">已尝试 {item.attempts} 次</span>{/if}
            </div>
            {#if item.body}<p class="mt-1 line-clamp-2 break-words text-xs text-ink-2">{item.body}</p>{/if}
            {#if item.link || item.url}
              <button
                type="button"
                class="mt-1 text-left text-xs text-accent-text hover:underline"
                onclick={() => openWebUrl(item.link || item.url || '', undefined, item.title || '推送详情')}
              >打开关联链接</button>
            {/if}
            <p class="mt-0.5 text-xs text-ink-3" title={fullTime(item.created_at)}>
              {item.channel_name || '提醒渠道'} · {timeAgo(item.created_at)}
            </p>
            {#if item.error}<p class="mt-1 break-words text-xs text-danger-text">{item.error}</p>{/if}
          </div>
          {#if meta.failed}
            <button
              class="btn btn-quiet shrink-0"
              disabled={busy === `retry:${item.id}`}
              onclick={() => void retryDelivery(item)}
            >{busy === `retry:${item.id}` ? '重发中…' : '重发'}</button>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
</Section>

{#if channel}
  {const c = $derived(channel)}
  <Modal title={c.existing ? '编辑渠道' : '添加提醒渠道'} width={460} locked={busy === c.id} onclose={() => (channel = null)}>
    <div class="flex flex-col gap-4">
      <Field label="发送到">
        <Select
          class="w-full"
          title="选择渠道类型"
          bind:value={c.type}
          disabled={c.existing}
          options={TYPES.map(([value, info]) => ({ value, label: info.label }))}
        />
      </Field>
      <Field label="名称"><input class="field" bind:value={c.name} placeholder={channelTypes[c.type].label} /></Field>
      {#each channelTypes[c.type].fields as field, __i (uniqueKey(field.key, __i))}
        {#if field.type === 'boolean'}
          <label class="flex items-center gap-2.5 text-sm"><input type="checkbox" checked={c.values[field.key] === 'true'} onchange={(e) => (c.values[field.key] = String(e.currentTarget.checked))} />{field.label}</label>
        {:else}
          <Field label="{field.label}{field.optional ? '（选填）' : ''}">
            <input
              class="field"
              type={field.password ? 'password' : 'text'}
              inputmode={field.type === 'number' ? 'numeric' : undefined}
              autocomplete="off"
              spellcheck="false"
              placeholder={c.existing && field.hidden ? '留空表示不修改' : field.placeholder}
              value={c.values[field.key] ?? ''}
              oninput={(e) => (c.values[field.key] = e.currentTarget.value)}
            />
          </Field>
        {/if}
      {/each}
    </div>
    {#snippet footer()}
      {#if c.existing}<button class="btn btn-quiet mr-auto text-danger-text" onclick={() => remove('channel', c.id, c.name)}>删除</button>{/if}
      <button class="btn" onclick={() => (channel = null)}>取消</button>
      <button class="btn btn-primary" disabled={busy === c.id || missing} onclick={saveChannel}>保存并测试</button>
    {/snippet}
  </Modal>
{/if}
{#if route}
  {const r = $derived(route)}
  <Modal title={data.routes.value.some((x) => x.id === r.id) ? '编辑提醒规则' : '添加提醒规则'} width={560} locked={busy === r.id} onclose={() => (route = null)}>
    <div class="flex flex-col gap-4">
      <Field label="名称"><input class="field" bind:value={r.name} placeholder="例如：重要通知" /></Field>
      <Field label="发生这些事时" group><div class="flex flex-wrap gap-1.5">{#each EVENTS as [value, label] (value)}<button type="button" class="chip" aria-pressed={r.event_types.includes(value)} onclick={() => (r.event_types = toggle(r.event_types, value))}>{label}</button>{/each}</div></Field>
      <Field label="通知到" group><div class="flex flex-wrap gap-1.5">{#each data.channels.value as c, __i (uniqueKey(c.id, __i))}<button type="button" class="chip" aria-pressed={r.channel_ids.includes(c.id)} onclick={() => (r.channel_ids = toggle(r.channel_ids, c.id))}>{c.name}</button>{/each}</div></Field>
      <Field label="只看这些吧" hint={r.forum_fids.length ? undefined : '没有选择时，所有贴吧都会提醒'} group><div class="flex flex-wrap gap-1.5">{#each data.forums.value as f, __i (uniqueKey(f.fid, __i))}<button type="button" class="chip" aria-pressed={r.forum_fids.includes(f.fid)} onclick={() => (r.forum_fids = toggle(r.forum_fids, f.fid))}>{forumTitle(f.fname)}</button>{/each}</div></Field>
      <Field label="防打扰">
        <Select
          class="w-full"
          title="防打扰聚合窗口"
          bind:value={r.aggregate_window_secs}
          options={WINDOWS.some((w) => w.value === r.aggregate_window_secs)
            ? WINDOWS
            : [...WINDOWS, { value: r.aggregate_window_secs, label: `合并 ${r.aggregate_window_secs} 秒内的` }]}
        />
      </Field>
      <div class="flex min-h-8 flex-wrap items-center gap-3 text-sm">
        <Switch checked={quiet} label="免打扰时段" onchange={setQuiet} />免打扰时段
        {#if quiet}<input class="field w-28!" type="time" bind:value={r.quiet_hours_start} aria-label="开始时间" />到<input class="field w-28!" type="time" bind:value={r.quiet_hours_end} aria-label="结束时间" />{/if}
      </div>
      <div class="flex items-center gap-3 text-sm"><Switch bind:checked={r.sound_enabled} label="提示音" />提示音</div>
    </div>
    {#snippet footer()}
      {#if data.routes.value.some((x) => x.id === r.id)}<button class="btn btn-quiet mr-auto text-danger-text" onclick={() => remove('route', r.id, r.name)}>删除</button>{/if}
      <button class="btn" onclick={() => (route = null)}>取消</button>
      <button class="btn btn-primary" disabled={busy === r.id || !r.event_types.length || !r.channel_ids.length} onclick={() => storeRoute({ ...$state.snapshot(r), name: r.name.trim() || '提醒规则' })}>保存</button>
    {/snippet}
  </Modal>
{/if}
