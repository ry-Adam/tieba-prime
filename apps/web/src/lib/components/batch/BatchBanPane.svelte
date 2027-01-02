<script lang="ts">
  import { SvelteSet } from 'svelte/reactivity';
  import { uniqueKey } from '$lib/utils/dedupe';
  import ChevronRight from 'lucide-svelte/icons/chevron-right';
  import { api, errorText } from '$lib/api';
  import { data } from '$lib/stores/data.svelte';
  import { upsert } from '$lib/stores/resource.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import type { BatchBanItem } from '$lib/types';
  import { forumTitle, timeAgo } from '$lib/utils/format';
  import { batchItemStatus, batchStatus } from '$lib/utils/labels';
  import Badge from '../ui/Badge.svelte';
  import BanReasonField from '../ui/BanReasonField.svelte';
  import DaysPicker from '../ui/DaysPicker.svelte';
  import Field from '../ui/Field.svelte';
  import ForumPicker from '../ui/ForumPicker.svelte';
  import State from '../ui/State.svelte';

  let fidChoice = $state<number | null>(null);
  let text = $state('');
  /** 识别结果跟着当时的贴吧走，换吧后必须重新识别，否则保护名单对不上 */
  let parsed = $state<{ fid: number; items: BatchBanItem[] } | null>(null);
  let parseSeq = 0;
  const excluded = new SvelteSet<string>();
  let days = $state(1);
  let reason = $state('');
  let busy = $state<'parse' | 'submit' | string | null>(null);

  $effect(() => data.jobs.ensure());
  // 刚失去吧务身份的贴吧不再算数
  const fid = $derived((data.managed.find((f) => f.fid === fidChoice) ?? data.managed[0])?.fid ?? null);
  const items = $derived(parsed && parsed.fid === fid ? parsed.items : null);
  const lines = $derived(text.split('\n').filter((l) => l.trim()).length);
  const ready = $derived((items ?? []).filter((i) => i.status === 'pending' && !excluded.has(i.id)));
  const guarded = $derived((items ?? []).filter((i) => i.status === 'skipped_protected').length);
  const broken = $derived((items ?? []).filter((i) => i.status === 'failed').length);

  async function parse() {
    if (fid === null) return;
    const mine = ++parseSeq;
    const target = fid;
    busy = 'parse';
    try {
      const found = await api.parseBatch(text, target);
      if (mine !== parseSeq) return;
      excluded.clear();
      if (found.length) parsed = { fid: target, items: found };
      else ui.toast('没有认出任何用户，请检查内容');
    } catch (e) {
      if (mine === parseSeq) ui.toast(errorText(e), 'danger');
    } finally {
      if (mine === parseSeq) busy = null;
    }
  }

  function choose(next: number) {
    parseSeq += 1;
    if (busy === 'parse') busy = null;
    parsed = null;
    fidChoice = next;
  }

  async function submit() {
    if (!parsed || !items || !ready.length) return;
    // 确认框打开期间名单可能变化，提交的永远是确认时看到的这一份
    const request = { account_id: null, fid: parsed.fid, day: days, reason: reason.trim(), items: $state.snapshot(ready) };
    const { ok } = await ui.ask({
      title: `在${forumTitle(data.forum(request.fid)?.fname ?? '')}封禁 ${ready.length} 人 ${days} 天？`,
      body: '会按安全的速度逐个处理，可以离开这个页面。',
      okLabel: `封禁 ${ready.length} 人`,
      danger: true,
    });
    if (!ok) return;
    busy = 'submit';
    try {
      const job = await api.createBatch(request);
      data.jobs.value = upsert(data.jobs.value, job, true);
      parsed = null;
      text = '';
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      busy = null;
    }
  }

  async function retry(job: (typeof data.jobs.value)[number]) {
    if (busy !== null) return;
    const { ok } = await ui.ask({
      title: `重试在${forumTitle(job.fname)}失败的 ${job.failed} 人？`,
      body: '将重新向贴吧发起封禁请求（可能耗时较长）。',
      okLabel: `重试 ${job.failed} 人`,
      danger: true,
    });
    if (!ok || busy !== null) return;
    busy = job.id;
    try {
      data.jobs.value = upsert(data.jobs.value, await api.retryBatch(job.id));
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      busy = null;
    }
  }
</script>

{#if data.forums.loaded && !data.managed.length}
  <State title="暂无管辖贴吧" />
{:else}
  <div class="@container"><div class="grid items-start gap-x-8 gap-y-10 @3xl:grid-cols-[minmax(0,1fr)_340px]">
  <section class="flex min-w-0 flex-col gap-4">
    <Field label="在哪个吧封禁" group>
      <ForumPicker forums={data.managed} value={fid} label="在哪个吧封禁" disabled={busy === 'submit'} onchange={choose} />
    </Field>
    {#if !items}
      <Field label="要封禁的人" hint="每行一个，贴吧号、用户名、主页链接、分享口令可以混着贴">
        <textarea class="field placeholder:text-ink-3/60" rows="10" bind:value={text} spellcheck="false" disabled={busy === 'parse'} placeholder="1234567890&#10;某某某&#10;https://tieba.baidu.com/home/main?id=tb.1.…"></textarea>
      </Field>
      <button class="btn btn-primary self-start disabled:bg-sunken disabled:text-ink-2 disabled:border-line-strong disabled:opacity-80" disabled={!text.trim() || busy !== null} onclick={parse}>{busy === 'parse' ? '正在识别…' : '识别名单'}</button>
      {#if lines}<p class="-mt-2 text-xs text-ink-3 tabular-nums">共 {lines} 行</p>{/if}
    {:else}
      <div class="overflow-hidden rounded-xl border border-line">
        <div class="flex flex-wrap items-center gap-3 border-b border-line bg-sunken px-3.5 py-2 text-sm">
          <span class="min-w-0 flex-[1_1_12rem]">可封禁 {ready.length} 人{guarded ? `，已保护 ${guarded} 人（吧务/白名单）` : ''}{broken ? `，${broken} 条没认出来` : ''}</span>
          <button class="link min-h-9 shrink-0 whitespace-nowrap" onclick={() => (parsed = null)}>返回修改</button>
        </div>
        <ul class="scroll-y max-h-72">
          {#each items as item, __i (uniqueKey(item.id, __i))}
            {const pending = $derived(item.status === 'pending')}
            <li class="border-b border-line last:border-0">
              <label class="flex items-center gap-3 px-3.5 py-2 text-sm {pending ? 'hover:bg-hover' : 'cursor-default'}">
                <input type="checkbox" disabled={!pending} checked={pending && !excluded.has(item.id)} onchange={(e) => (e.currentTarget.checked ? excluded.delete(item.id) : excluded.add(item.id))} />
                <span class="min-w-0 flex-1 {pending ? '' : 'opacity-70'}">
                  <span class="block truncate">{item.nick_name || item.raw_input}</span>
                  {#if item.nick_name && item.nick_name !== item.raw_input}<span class="block truncate text-xs text-ink-3">{item.raw_input}</span>{/if}
                </span>
                {#if item.status === 'failed'}<span class="text-xs text-danger-text">{item.error || '用户不存在'}</span>
                {:else if !pending}<Badge tone={batchItemStatus[item.status]?.tone}>{batchItemStatus[item.status]?.label ?? '不会封禁'}</Badge>{/if}
                {#if item.portrait}<button
                    type="button"
                    class="link text-xs pointer-coarse:min-h-9 pointer-coarse:min-w-9"
                    onclick={() => {
                      data.seedUser({ portrait: item.portrait, nick_name: item.nick_name || undefined });
                      ui.openProfile(item.portrait);
                    }}>档案</button
                  >{/if}
              </label>
            </li>
          {/each}
        </ul>
      </div>
      <DaysPicker bind:value={days} />
      <BanReasonField bind:value={reason} compact disabled={busy === 'submit'} testId="batch-ban-reason" />
      <button class="btn btn-danger self-start" disabled={!ready.length || busy !== null} onclick={submit}>{busy === 'submit' ? '正在提交…' : `封禁 ${ready.length} 人 ${days} 天`}</button>
    {/if}
  </section>

  <section class="min-w-0">
    <h3 class="mb-2 font-medium">任务记录</h3>
    {#if data.jobs.error && !data.jobs.value.length}<State compact text={data.jobs.error} retry={() => data.jobs.load()} />
    {:else if !data.jobs.loaded && data.jobs.loading}<State compact loading />{:else}
      <ul class="border-t border-line">
        {#each data.jobs.value as job, __i (uniqueKey(job.id, __i))}
          {const done = $derived(job.completed + job.failed)}
          <li class="border-b border-line">
            <details class="group">
              <summary class="flex items-center gap-3 py-3">
                <ChevronRight size={14} class="shrink-0 text-ink-3 transition-transform group-open:rotate-90" />
                <span class="min-w-0 flex-1">
                  <span class="block truncate">{forumTitle(job.fname)}，封禁 {job.day} 天{job.reason ? `（${job.reason}）` : ''}</span>
                  <span class="block text-xs text-ink-3 tabular-nums">{timeAgo(job.created_at)} · 已处理 {done} / {job.total}{job.failed ? ` · 失败 ${job.failed}` : ''}</span>
                </span>
                <Badge tone={batchStatus[job.status].tone}>{batchStatus[job.status].label}</Badge>
              </summary>
              <ul class="scroll-y mb-3 max-h-64 rounded-lg bg-sunken px-3.5 py-1.5 text-sm">
                {#each job.items as item, __i (uniqueKey(item.id, __i))}
                  <li class="flex items-center gap-3 py-1">
                    <button
                      class="min-w-0 flex-1 truncate text-left hover:text-accent-text"
                      disabled={!item.portrait}
                      onclick={() => {
                        data.seedUser({ portrait: item.portrait, nick_name: item.nick_name || undefined });
                        ui.openProfile(item.portrait);
                      }}>{item.nick_name || item.raw_input}</button
                    >
                    {#if item.error}<span class="truncate text-xs text-danger-text">{item.error}</span>{/if}
                    <Badge tone={batchItemStatus[item.status]?.tone}>{batchItemStatus[item.status]?.label ?? '已处理'}</Badge>
                  </li>
                {/each}
              </ul>
            </details>
            {#if job.status === 'running' || job.status === 'pending'}
              <div class="mb-3 h-1 overflow-hidden rounded-full bg-sunken" role="progressbar" aria-label="封禁进度" aria-valuemin="0" aria-valuemax={job.total} aria-valuenow={done}>
                <div class="h-full origin-left rounded-full bg-accent transition-transform duration-300" style:transform="scaleX({job.total ? done / job.total : 0})"></div>
              </div>
            {:else if job.failed > 0}
              <button class="btn mb-3" disabled={busy !== null} onclick={() => retry(job)}>重试失败的 {job.failed} 人</button>
            {/if}
          </li>
        {:else}<li class="py-6 text-sm text-ink-3">暂无批量封禁记录</li>{/each}
      </ul>
    {/if}
  </section>
  </div></div>
{/if}
