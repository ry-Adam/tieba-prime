<script lang="ts">
  import ChevronRight from 'lucide-svelte/icons/chevron-right';
  import { assistant } from '$lib/stores/assistant.svelte';
  import { data } from '$lib/stores/data.svelte';
  import type { ActionConfirmCard, JsonValue } from '$lib/types';
  import { forumTitle } from '$lib/utils/format';
  import { actionText, permissionDomain } from '$lib/utils/labels';
  import { redact } from '$lib/utils/redact';
  import {
    computeExcludedTargets,
    dedupeConfirmForumEntries,
    formatConfirmButtonLabel,
    invertExcludedTargets,
    parseBatchTargets,
    toggleExcludedTarget,
  } from './confirmTargets';

  let { card }: { card: ActionConfirmCard } = $props();
  let now = $state(Date.now());
  let excludedByToken = $state<Record<string, string[]>>({});

  $effect(() => {
    if (card.status !== 'pending') return;
    const timer = setInterval(() => (now = Date.now()), 5000);
    return () => clearInterval(timer);
  });
  const status = $derived(card.status === 'pending' && new Date(card.expires_at).getTime() <= now ? 'expired' : card.status);
  const RESULT: Record<string, string> = { confirmed: '已执行', cancelled: '已取消', expired: '已过期，请重新发起', failed: '执行失败' };

  const LABELS: Record<string, string> = {
    fid: '贴吧', fids: '贴吧', fname: '贴吧', forum_name: '贴吧', target: '对象', nick_name: '昵称', user_name: '用户名', tieba_uid: '贴吧号',
    day: '天数', block_days: '天数', also_block_days: '同时封禁天数', reason: '理由', tid: '帖子编号', pid: '楼层编号', title: '标题',
    name: '名称', interval_hours: '续封间隔（小时）', total_rounds: '续封次数', also_add_loop_ban: '循环封禁',
    also_block_now: '立即执行首轮封禁', evidence: '判定依据', scanned_threads: '扫描帖数', cascade_thread: '连同整帖删除',
    enabled: '启用', url: '网址', count: '数量', content: '内容', alias: '备注名', tags: '标签', memo: '说明', color: '颜色',
    is_whitelisted: '白名单', whitelisted: '白名单', description: '说明', scope: '使用场景', forum_fids: '适用贴吧', dry_run: '演练模式',
    channel_type: '渠道类型', config: '渠道设置', keywords: '关键词', category: '分类', status: '状态', portrait: '用户标识',
    refuse: '驳回', appeal_ids: '申诉编号', users: '名单', targets: '名单', items: '名单',
  };
  const show = (key: string, value: JsonValue): string => {
    if (value === null || value === '') return '（空）';
    if (Array.isArray(value)) return value.length ? value.map((v) => show(key, v)).join('、') : '（空）';
    if ((key === 'fid' || key === 'fids' || key === 'forum_fids') && typeof value === 'number') {
      const forum = data.forum(value);
      return forum ? forumTitle(forum.fname) : String(value);
    }
    if (typeof value === 'boolean') return value ? '是' : '否';
    if (typeof value === 'object') return Object.entries(value).map(([k, v]) => `${LABELS[k] ?? k}：${show(k, v ?? null)}`).join('；');
    return key.endsWith('action') ? actionText(String(value)) : String(value);
  };

  // 密钥类内容先隐去再展示，用户能看出改了什么，但不会把密钥摊在屏幕上
  const redactedPayload = $derived(redact(card.payload));
  const batchTargets = $derived(parseBatchTargets(redactedPayload));
  const excludedTargets = $derived(
    computeExcludedTargets(batchTargets, excludedByToken[card.token] ?? []),
  );
  const excludedSet = $derived(new Set(excludedTargets));
  const selectedCount = $derived(batchTargets.length - excludedTargets.length);

  const entries = $derived.by(() => {
    const payload = redactedPayload;
    if (typeof payload !== 'object' || payload === null || Array.isArray(payload)) return [];
    const hasBatchTargets = batchTargets.length > 0;
    const raw = Object.entries(payload).flatMap(([key, value]) => {
      if (hasBatchTargets && key === 'targets') return [];
      return value === undefined || value === null || value === ''
        ? []
        : [{ key, label: LABELS[key], value: show(key, value) }];
    });
    return dedupeConfirmForumEntries(raw);
  });
  /** 认得的字段直接列出来，其余收在「其他内容」里，保证用户能看到全部 */
  const rows = $derived(entries.filter((e) => e.label));
  const others = $derived(entries.filter((e) => !e.label));

  const confirmButtonLabel = $derived(
    formatConfirmButtonLabel({
      answering: assistant.answering === card.token,
      totalTargets: batchTargets.length,
      selectedCount,
    }),
  );

  function setExcluded(next: string[]) {
    excludedByToken = { ...excludedByToken, [card.token]: next };
  }

  function handleToggle(target: string) {
    if (status !== 'pending' || assistant.answering !== null) return;
    setExcluded(toggleExcludedTarget(excludedTargets, target));
  }

  function handleSelectAll() {
    if (status !== 'pending' || assistant.answering !== null) return;
    setExcluded([]);
  }

  function handleInvert() {
    if (status !== 'pending' || assistant.answering !== null) return;
    setExcluded(invertExcludedTargets(batchTargets, excludedTargets));
  }

  function handleConfirm() {
    if (batchTargets.length > 0 && selectedCount === 0) return;
    void assistant.answer(card.token, true, excludedTargets.length > 0 ? excludedTargets : undefined);
  }
</script>

<article class="mt-3 overflow-hidden rounded-xl border {status === 'pending' ? 'border-line-strong' : 'border-line opacity-80'} bg-raised" aria-label="操作确认卡：{card.title}">
  <div class="px-3.5 py-3">
    <p class="text-xs text-ink-3">{permissionDomain[card.domain].label}</p>
    <h4 class="font-medium">{card.title}</h4>
    {#if card.summary}<p class="read mt-0.5 text-sm text-ink-2">{card.summary}</p>{/if}
    {#if rows.length}
      <dl class="mt-2.5 grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 border-t border-line pt-2.5 text-sm">
        {#each rows as row (row.key)}<dt class="text-ink-3">{row.label}</dt><dd class="min-w-0 break-words">{row.value}</dd>{/each}
      </dl>
    {/if}
    {#if batchTargets.length > 0}
      <section class="mt-2.5 border-t border-line pt-2.5" aria-label="处置名单">
        <div class="flex items-center justify-between gap-2">
          <h5 class="text-xs font-medium text-ink-2">
            处置名单（已选 {selectedCount} / 共 {batchTargets.length} 人）
          </h5>
          {#if status === 'pending' && batchTargets.length > 1}
            <div class="flex items-center gap-2 text-xs">
              <button
                type="button"
                class="text-accent-text hover:underline disabled:cursor-not-allowed disabled:opacity-40 max-md:min-h-9 max-md:px-2.5 pointer-coarse:min-h-9 pointer-coarse:px-2.5"
                disabled={assistant.answering !== null || excludedTargets.length === 0}
                onclick={handleSelectAll}
              >全选</button>
              <span class="text-line-strong" aria-hidden="true">/</span>
              <button
                type="button"
                class="text-accent-text hover:underline disabled:cursor-not-allowed disabled:opacity-40 max-md:min-h-9 max-md:px-2.5 pointer-coarse:min-h-9 pointer-coarse:px-2.5"
                disabled={assistant.answering !== null}
                onclick={handleInvert}
              >反选</button>
            </div>
          {/if}
        </div>
        <ul class="mt-1.5 max-h-60 divide-y divide-line overflow-y-auto rounded-lg border border-line bg-sunken">
          {#each batchTargets as item (item.target)}
            {const checked = $derived(!excludedSet.has(item.target))}
            <li>
              <label
                class="flex items-start gap-2.5 px-2.5 py-2 text-sm transition-colors {status === 'pending' ? 'hover:bg-hover' : 'cursor-default'} {checked ? '' : 'opacity-60'}"
              >
                <input
                  type="checkbox"
                  class="mt-0.5"
                  {checked}
                  disabled={status !== 'pending' || assistant.answering !== null}
                  onchange={() => handleToggle(item.target)}
                />
                <div class="min-w-0 flex-1">
                  <div class="flex flex-wrap items-baseline gap-x-1.5 gap-y-0.5">
                    <span class="font-medium break-all {checked ? 'text-ink' : 'text-ink-3 line-through'}">{item.displayName}</span>
                    {#if item.secondaryTarget}
                      <span class="text-xs break-all text-ink-3">{item.secondaryTarget}</span>
                    {/if}
                  </div>
                  {#if item.evidence}
                    <p class="mt-0.5 line-clamp-2 text-xs leading-relaxed break-words text-ink-2">{item.evidence}</p>
                  {/if}
                </div>
              </label>
            </li>
          {/each}
        </ul>
      </section>
    {/if}
    {#if others.length}
      <details class="group mt-2 text-xs text-ink-3">
        <summary class="flex items-center gap-1 hover:text-ink pointer-coarse:min-h-9"><ChevronRight size={12} class="transition-transform group-open:rotate-90" />其他内容（{others.length} 项）</summary>
        <dl class="mt-1.5 grid max-h-48 grid-cols-[auto_1fr] gap-x-3 gap-y-1 overflow-y-auto rounded-lg bg-sunken p-2.5">
          {#each others as row (row.key)}<dt>{row.key}</dt><dd class="read min-w-0 text-ink-2">{row.value}</dd>{/each}
        </dl>
      </details>
    {/if}
  </div>
  {#if status === 'pending'}
    <div class="flex gap-2 border-t border-line p-2.5">
      <button class="btn flex-1" disabled={assistant.answering !== null} onclick={() => assistant.answer(card.token, false)}>取消</button>
      <button
        class="btn btn-primary flex-1"
        disabled={assistant.answering !== null || (batchTargets.length > 0 && selectedCount === 0)}
        onclick={handleConfirm}
      >{confirmButtonLabel}</button>
    </div>
  {:else}
    <p class="border-t border-line px-3.5 py-2 text-sm {status === 'confirmed' ? 'text-ok-text' : status === 'failed' ? 'text-danger-text' : 'text-ink-3'}">{RESULT[status] ?? '已处理'}</p>
  {/if}
</article>
