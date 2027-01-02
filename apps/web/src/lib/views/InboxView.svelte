<script lang="ts">
  import Select from '$lib/components/ui/Select.svelte';
  import { isImeComposing } from '$lib/utils/keyboard';
  import { untrack } from 'svelte';
  import { uniqueKey } from '$lib/utils/dedupe';
  import ChevronLeft from 'lucide-svelte/icons/chevron-left';
  import ChevronRight from 'lucide-svelte/icons/chevron-right';
  import CircleCheck from 'lucide-svelte/icons/circle-check-big';
  import ExternalLink from 'lucide-svelte/icons/external-link';
  import FlaskConical from 'lucide-svelte/icons/flask-conical';
  import ScanSearch from 'lucide-svelte/icons/scan-search';
  import { openForumByName, recover, sendToRuleTest } from '$lib/actions';
  import { api, errorText, type ReviewDecision } from '$lib/api';
  import RichText from '$lib/components/browse/RichText.svelte';
  import Badge from '$lib/components/ui/Badge.svelte';
  import DaysPicker from '$lib/components/ui/DaysPicker.svelte';
  import State from '$lib/components/ui/State.svelte';
  import { data } from '$lib/stores/data.svelte';
  import { swrCache } from '$lib/stores/swr-cache';
  import { ui } from '$lib/stores/ui.svelte';
  import { workspace } from '$lib/stores/workspace.svelte';
  import type { ReviewQueueItem } from '$lib/types';
  import { forumTitle, levelTier, percent, timeAgo } from '$lib/utils/format';
  import { actionText, categoryText, reviewKind } from '$lib/utils/labels';
  import { imageUrl } from '$lib/utils/links';

  type EnrichedImage = string | { thumb_url?: string | null; origin_url?: string | null };
  type EnrichedReview = ReviewQueueItem & {
    parent_content?: string | null;
    cleaned_content?: string | null;
    images?: EnrichedImage[] | null;
    image_urls?: string[] | null;
  };

  function reviewImages(item: ReviewQueueItem): Array<{ thumb: string; origin: string }> {
    const ext = item as EnrichedReview;
    const raw = ext.images?.length ? ext.images : ext.image_urls ?? [];
    return raw
      .map((entry) => {
        if (typeof entry === 'string') {
          const url = imageUrl(entry);
          return url ? { thumb: url, origin: url } : null;
        }
        const origin = imageUrl(entry.origin_url || entry.thumb_url);
        const thumb = imageUrl(entry.thumb_url || entry.origin_url);
        return origin && thumb ? { thumb, origin } : null;
      })
      .filter((x): x is { thumb: string; origin: string } => x !== null);
  }

  let { focused }: { focused: boolean } = $props();

  let fid = $state<number | null>(null);
  let currentId = $state<string | null>(null);
  let days = $state(1);
  let reason = $state('');
  let busy = $state(false);
  let confirming = $state(false);
  let listEl = $state<HTMLElement>();

  $effect(() => {
    data.reviews.ensure();
    data.forums.ensure();
  });

  const hasPatrolEnabled = $derived(data.managed.some((f) => f.patrol_enabled));

  function openPatrolSettings() {
    const target = data.managed.find((f) => f.patrol_enabled) ?? data.managed[0];
    if (target) {
      workspace.openForum(target.fid, target.fname, 'patrol');
      return;
    }
    ui.rulesScope = 'forum_patrol';
    workspace.openPage('rules');
  }

  const forums = $derived([...new Map(data.reviews.value.map((r) => [r.fid, r.fname])).entries()]);
  const items = $derived(fid === null ? data.reviews.value : data.reviews.value.filter((r) => r.fid === fid));
  const index = $derived(Math.max(0, items.findIndex((r) => r.id === currentId)));
  const current = $derived<ReviewQueueItem | undefined>(items[index]);
  const shownId = $derived(current?.id);
  const currentExt = $derived(current as EnrichedReview | undefined);
  const currentParent = $derived(currentExt?.parent_content?.trim() || '');
  const currentCleaned = $derived(
    currentExt?.cleaned_content?.trim() && currentExt.cleaned_content.trim() !== (current?.content ?? '').trim()
      ? currentExt.cleaned_content.trim()
      : '',
  );
  const currentImages = $derived(current ? reviewImages(current) : []);

  // 换到下一条时带上它自己的建议天数
  $effect(() => {
    if (!shownId) return;
    untrack(() => {
      days = current?.suggested_block_days || 1;
      reason = '';
      listEl?.querySelector(`[data-id="${CSS.escape(shownId)}"]`)?.scrollIntoView({ block: 'nearest' });
    });
  });

  function step(delta: number) {
    const next = items[index + delta];
    if (next) currentId = next.id;
  }

  const DONE: Record<ReviewDecision, string> = {
    approve_delete: '已删除',
    approve_block: '已删除并封禁',
    dismiss: '已放行',
    dismiss_add_lore: '已放行，并记为正常内容的例子',
  };

  async function decide(decision: ReviewDecision) {
    const item = current;
    if (!item || busy || confirming) return;
    if (decision !== 'dismiss') {
      const prompt =
        decision === 'approve_delete'
          ? {
              title: `确认删除 ${item.author_name} 的这条内容？`,
              body: `将删除「${item.thread_title || item.content || '该条待审内容'}」。`,
              okLabel: '确认删帖',
              danger: true,
            }
          : decision === 'approve_block'
            ? {
                title: `确认删帖并封禁 ${item.author_name} ${days} 天？`,
                body: `将删除该条内容，并在「${forumTitle(item.fname)}」封禁该用户 ${days} 天。`,
                okLabel: `删并封 ${days} 天`,
                danger: true,
              }
            : {
                title: '放行并写入白名单示例？',
                body: `将放行 ${item.author_name} 的这条内容，并把当前文本记入正常内容示例（影响后续巡检判定）。`,
                okLabel: '确认放行并记住',
                danger: false,
              };
      confirming = true;
      let ok: boolean;
      try {
        ({ ok } = await ui.ask(prompt));
      } finally {
        confirming = false;
      }
      if (!ok || busy) return;
    }
    const at = data.reviews.value.findIndex((r) => r.id === item.id);
    if (at === -1) return;
    const body = {
      decision,
      block_days: decision === 'approve_block' ? days : undefined,
      reason: reason.trim() || undefined,
    };
    busy = true;
    // 先翻到下一条，失败再放回原位
    currentId = (items[index + 1] ?? items[index - 1])?.id ?? null;
    data.reviews.value = data.reviews.value.filter((r) => r.id !== item.id);
    try {
      await api.decideReview(item.id, body);
      const deleted = decision === 'approve_delete' || decision === 'approve_block';
      ui.toast(
        `${DONE[decision]}：${item.author_name}`,
        'success',
        deleted ? { label: '恢复内容', run: () => void recover({ fid: item.fid, tid: item.tid, pid: item.cid ?? item.pid }) } : undefined,
      );
      if (decision === 'dismiss_add_lore') data.lore.reset();
    } catch (e) {
      const list = data.reviews.value;
      data.reviews.value = list.toSpliced(Math.min(at, list.length), 0, item);
      currentId = item.id;
      ui.toast(`没有处理成功：${errorText(e)}`, 'danger');
    } finally {
      busy = false;
    }
  }

  function onkeydown(event: KeyboardEvent) {
    if (!focused || ui.hasLayer || busy || confirming || event.metaKey || event.ctrlKey || event.altKey || isImeComposing(event)) return;
    if (event.target instanceof Element && event.target.closest('input, textarea, select, [contenteditable]')) return;
    const key = event.key.toLowerCase();
    const actions: Record<string, () => void> = {
      j: () => step(1),
      k: () => step(-1),
      arrowdown: () => step(1),
      arrowup: () => step(-1),
    };
    // 按住不放只允许翻页，避免连续误删
    if (!event.repeat) {
      Object.assign(actions, {
        d: () => void decide('approve_delete'),
        b: () => void decide('approve_block'),
        i: () => void decide('dismiss'),
        r: () => void decide('dismiss_add_lore'),
      });
    }
    const action = actions[key];
    if (!action) return;
    event.preventDefault();
    action();
  }
</script>

<svelte:window {onkeydown} />

<div class="flex h-full flex-col bg-panel">
  <div class="min-h-0 flex-1">
{#if !data.reviews.loaded}
  {#if data.reviews.error}<State title="待审内容加载失败" text={data.reviews.error} retry={() => data.reviews.load()} />
  {:else}
    <div class="flex h-full bg-panel max-md:flex-col" aria-busy="true" aria-label="正在加载待审箱">
      <div class="flex w-[320px] shrink-0 flex-col border-r border-line max-lg:w-[260px] max-md:w-full max-md:border-r-0 max-md:border-b">
        <div class="flex h-12 shrink-0 items-center justify-between border-b border-line px-4 text-sm">
          <span class="font-medium text-ink">待审箱</span>
          <span class="h-7 w-24 animate-pulse rounded-lg bg-sunken"></span>
        </div>
        <div class="divide-y divide-line p-2">
          {#each [0, 1, 2, 3] as row (row)}
            <div class="space-y-2 p-2.5">
              <span class="block h-3.5 w-2/3 animate-pulse rounded-sm bg-sunken"></span>
              <span class="block h-3 w-full animate-pulse rounded-sm bg-sunken/70"></span>
            </div>
          {/each}
        </div>
      </div>
      <div class="flex min-w-0 flex-1 flex-col p-6 max-md:p-4">
        <span class="h-5 w-1/3 animate-pulse rounded-sm bg-sunken"></span>
        <span class="mt-4 h-28 w-full animate-pulse rounded-xl bg-sunken"></span>
        <span class="mt-4 h-20 w-full animate-pulse rounded-xl bg-sunken/70"></span>
      </div>
    </div>
  {/if}
{:else if !data.reviews.value.length}
  <State
    icon={CircleCheck}
    title="暂无待审内容"
  >
    <button type="button" class="btn btn-primary" onclick={openPatrolSettings}>
      <ScanSearch size={14} />{hasPatrolEnabled ? '管理自动巡检' : '去开启自动巡检'}
    </button>
  </State>
{:else}
  <div class="flex h-full bg-panel max-md:flex-col">
    <div class="flex w-[320px] shrink-0 flex-col border-r border-line max-lg:w-[260px] max-md:w-full max-md:border-r-0 max-md:border-b">
      <div class="flex min-h-12 shrink-0 flex-wrap items-center gap-2 border-b border-line px-4 text-sm">
        <span class="shrink-0 whitespace-nowrap font-medium tabular-nums">{items.length} 条待审</span>
        <span class="flex shrink-0 items-center whitespace-nowrap md:hidden">
          <button class="btn btn-quiet btn-icon" aria-label="上一条" disabled={index === 0} onclick={() => step(-1)}><ChevronLeft size={18} /></button>
          <span class="text-ink-3 tabular-nums">{index + 1} / {items.length}</span>
          <button class="btn btn-quiet btn-icon" aria-label="下一条" disabled={index >= items.length - 1} onclick={() => step(1)}><ChevronRight size={18} /></button>
        </span>
        <Select
          class="ml-auto min-w-24 flex-1 max-w-40"
          ariaLabel="按贴吧筛选"
          title="按贴吧筛选"
          value={fid ?? ''}
          options={[{ value: '', label: '全部贴吧' }, ...forums.map(([id, name]) => ({ value: id, label: forumTitle(name) }))]}
          onchange={(v) => (fid = Number(v) || null)}
        />
      </div>
      <ul bind:this={listEl} class="scroll-y min-h-0 flex-1 max-md:hidden">
        {#each items as item, __i (uniqueKey(item.id, __i))}
          <li data-id={item.id}>
            <button
              class="block w-full border-b border-line px-4 py-2.5 text-left {item.id === shownId ? 'bg-accent-soft' : 'hover:bg-hover'}"
              aria-current={item.id === shownId}
              onclick={() => (currentId = item.id)}
            >
              <span class="flex items-center gap-2 text-xs text-ink-3">
                <span class="min-w-0 flex-1 truncate">{item.author_name} · {forumTitle(item.fname)}</span>
                <span class="tabular-nums">{percent(item.confidence)}</span>
              </span>
              <span class="mt-0.5 line-clamp-2 text-sm">{item.content || item.thread_title}</span>
              <span class="mt-0.5 block truncate text-xs text-warn-text">{categoryText(item.category)}</span>
            </button>
          </li>
        {/each}
      </ul>
    </div>

    {#if current}
      <div class="flex min-h-0 min-w-0 flex-1 flex-col">
        <div class="scroll-y min-h-0 flex-1">
          <div class="mx-auto max-w-[680px] px-7 pt-7 pb-40 max-md:px-4 max-md:pt-4 md:pb-6">
            <div class="flex flex-wrap items-center gap-x-2 gap-y-1 text-sm text-ink-3">
              <button class="hover:text-accent-text pointer-coarse:min-h-9" onclick={() => openForumByName(current.fname)}>{forumTitle(current.fname)}</button>
              <span>{reviewKind(current)}</span><span>{timeAgo(current.created_at)}</span>
            </div>
            <h2 class="mt-1 text-lg font-semibold text-pretty">{current.thread_title || '（无标题）'}</h2>
            <div class="mt-4 rounded-xl bg-sunken p-4">
              {#if currentParent}
                <details class="mb-3 rounded-lg border border-line bg-panel/70 px-3 py-2 text-sm text-ink-2">
                  <summary class="cursor-pointer select-none text-xs text-ink-3 hover:text-ink">上级楼层上下文</summary>
                  <p class="read mt-1.5 whitespace-pre-wrap">{currentParent}</p>
                </details>
              {/if}
              <div class="flex items-center gap-2 text-sm">
                <button
                  class="font-medium hover:text-accent-text pointer-coarse:min-h-9"
                  onclick={() => {
                    data.seedUser({
                      portrait: current.portrait,
                      nick_name: current.author_name,
                      level: current.author_level || undefined,
                    });
                    ui.openProfile(current.portrait);
                  }}>{current.author_name}</button
                >
                {#if current.author_level > 0}<span class="lv-diamond {levelTier(current.author_level)} shrink-0" title="本吧等级 Lv.{current.author_level}"><span>{current.author_level}</span></span>{/if}
              </div>
              <div class="read mt-2 text-read"><RichText text={current.content || '（没有文字内容）'} /></div>
              {#if currentImages.length}
                <div class="mt-3 flex flex-wrap gap-2">
                  {#each currentImages as img, idx (uniqueKey(img.origin + idx, idx))}
                    <button
                      type="button"
                      class="overflow-hidden rounded-lg border border-line bg-panel hover:opacity-90"
                      aria-label="查看大图 {idx + 1}"
                      onclick={() => (ui.lightbox = { images: currentImages.map((x) => x.origin), index: idx })}
                    >
                      <img src={img.thumb} alt="附带图片 {idx + 1}" referrerpolicy="no-referrer" loading="lazy" decoding="async" class="size-20 object-cover" />
                    </button>
                  {/each}
                </div>
              {/if}
              {#if currentCleaned}
                <details class="mt-3 rounded-lg border border-line bg-panel/70 px-3 py-2 text-sm text-ink-2">
                  <summary class="cursor-pointer select-none text-xs text-ink-3 hover:text-ink">查看清洗后判定文本</summary>
                  <p class="read mt-1.5 whitespace-pre-wrap">{currentCleaned}</p>
                </details>
              {/if}
            </div>

            <dl class="mt-5 grid grid-cols-[72px_1fr] gap-x-3 gap-y-2.5 text-base">
              <dt class="text-ink-3">判断</dt>
              <dd class="flex flex-wrap items-center gap-2"><Badge tone="warn">{categoryText(current.category, '疑似违规')}</Badge><span class="tabular-nums">把握 {percent(current.confidence)}</span></dd>
              <dt class="text-ink-3">原因</dt>
              <dd class="read">{current.reason || '没有给出说明'}</dd>
              <dt class="text-ink-3">建议</dt>
              <dd>{actionText(current.suggested_action)}{current.suggested_block_days ? ` ${current.suggested_block_days} 天` : ''}</dd>
              <dt class="text-ink-3">来自</dt>
              <dd>{current.preset_name}{#if current.matched_lore_titles.length}<span class="text-ink-2">，命中吧规：{current.matched_lore_titles.join('、')}</span>{/if}</dd>
            </dl>

            <div class="mt-5 flex flex-wrap gap-2">
              <button
                class="btn"
                onclick={() => {
                  swrCache.seedThreadPreview({
                    tid: current.tid,
                    fid: current.fid,
                    fname: current.fname,
                    title: current.thread_title || undefined,
                    author_name: current.author_name || undefined,
                    author_portrait: current.portrait || undefined,
                  });
                  workspace.openThread({
                    tid: current.tid,
                    fid: current.fid,
                    pid: current.pid,
                    floor: current.floor,
                    title: current.thread_title,
                  });
                }}><ExternalLink size={14} />看原帖</button
              >
              <button
                class="btn"
                onclick={() =>
                  sendToRuleTest({
                    forum: current.fname,
                    title: current.thread_title,
                    content: current.content,
                    author: current.author_name,
                    level: current.author_level,
                  })}><FlaskConical size={14} />送去规则试跑</button
              >
            </div>
            <div class="mt-6 flex flex-col gap-3 border-t border-line pt-5">
              <span class="text-sm text-ink-2">封禁天数</span>
              <DaysPicker bind:value={days} />
              <input class="field" bind:value={reason} maxlength="60" placeholder="处理理由（选填）" aria-label="处理理由" />
            </div>
          </div>
        </div>
        <div class="grid shrink-0 grid-cols-4 gap-2 border-t border-line bg-panel p-3 max-lg:grid-cols-2 max-md:gap-1.5 max-md:px-2.5 max-md:pt-2 max-md:pb-[max(0.5rem,env(safe-area-inset-bottom))]">
          {#snippet act(key: string, label: string, style: string, decision: ReviewDecision)}
            <button type="button" class="btn {style} h-10 max-md:h-9 max-md:px-2 max-md:text-xs" disabled={busy || confirming} onclick={() => decide(decision)}>{label}<span class="kbd touch:hidden {style === 'btn-danger' ? 'border-white/30 bg-white/15 text-white' : style === 'btn-danger-outline' ? 'border-danger/30 bg-danger-soft text-danger-text' : ''}">{key}</span></button>
          {/snippet}
          {@render act('D', '删帖', 'btn-danger-outline', 'approve_delete')}
          {@render act('B', `删并封 ${days} 天`, 'btn-danger', 'approve_block')}
          {@render act('I', '放行', '', 'dismiss')}
          {@render act('R', '放行并记住', '', 'dismiss_add_lore')}
        </div>
        <p class="shrink-0 pb-2.5 text-center text-xs text-ink-3 touch:hidden"><span class="kbd">J</span> 下一条 · <span class="kbd">K</span> 上一条</p>
      </div>
    {/if}
  </div>
{/if}
  </div>
</div>
