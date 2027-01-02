<script lang="ts">
  import Select from '$lib/components/ui/Select.svelte';
  import { untrack } from 'svelte';
  import { SvelteSet } from 'svelte/reactivity';
  import CheckCircle2 from 'lucide-svelte/icons/check-circle-2';
  import ExternalLink from 'lucide-svelte/icons/external-link';
  import Filter from 'lucide-svelte/icons/filter';
  import RefreshCw from 'lucide-svelte/icons/refresh-cw';
  import Search from 'lucide-svelte/icons/search';
  import ShieldAlert from 'lucide-svelte/icons/shield-alert';
  import ShieldCheck from 'lucide-svelte/icons/shield-check';
  import Trash2 from 'lucide-svelte/icons/trash-2';
  import X from 'lucide-svelte/icons/x';
  import {
    ApiError,
    api,
    errorText,
    type KeywordAutoConfig,
    type KeywordIdentifyItem,
  } from '$lib/api';
  import Avatar from '$lib/components/ui/Avatar.svelte';
  import Segmented from '$lib/components/ui/Segmented.svelte';
  import State from '$lib/components/ui/State.svelte';
  import { data } from '$lib/stores/data.svelte';
  import { swrCache } from '$lib/stores/swr-cache';
  import { ui } from '$lib/stores/ui.svelte';
  import { workspace } from '$lib/stores/workspace.svelte';
  import { uniqueKey } from '$lib/utils/dedupe';
  import { forumTitle, fullTime, timeAgo } from '$lib/utils/format';
  import { isImeComposing } from '$lib/utils/keyboard';
  import { imageUrl, portraitUrl } from '$lib/utils/links';

  let { fid, fname = '', reload = 0 }: { fid: number; fname?: string; reload?: number } = $props();

  const PAGE_SIZE = 20;
  const MAX_BATCH = 20;
  const MAX_VISIBLE_CHIPS = 16;

  type ModeKey = 'pending' | 'history';
  type ItemTypeFilter = 0 | 1 | 2;
  type DealType = 1 | 2 | 3;
  type TimeDays = 3 | 7 | 30 | 90 | 180 | 365;

  const MODE_OPTIONS: ReadonlyArray<{ value: ModeKey; label: string }> = [
    { value: 'pending', label: '待处理' },
    { value: 'history', label: '历史贴检索' },
  ];

  const TYPE_OPTIONS: ReadonlyArray<{ value: ItemTypeFilter; label: string }> = [
    { value: 0, label: '全部' },
    { value: 1, label: '主题贴' },
    { value: 2, label: '回复' },
  ];

  const HISTORY_TYPE_OPTIONS: ReadonlyArray<{ value: ItemTypeFilter; label: string }> = [
    { value: 0, label: '全部' },
    { value: 1, label: '主题贴' },
  ];

  const TIME_DAYS_OPTIONS: ReadonlyArray<{ value: TimeDays; label: string }> = [
    { value: 3, label: '近3天' },
    { value: 7, label: '近7天' },
    { value: 30, label: '近1个月' },
    { value: 90, label: '近3个月' },
    { value: 180, label: '近半年' },
    { value: 365, label: '近1年' },
  ];

  const DELETE_REASON_PRESETS = ['广告引流', '引战辱骂', '刷屏灌水', '违禁违规', '无关内容'] as const;

  let mode = $state<ModeKey>('pending');
  let itemType = $state<ItemTypeFilter>(0);
  let timeDays = $state<TimeDays>(7);
  let keywordInput = $state('');
  let appliedKeyword = $state('');
  let userClearedKeyword = $state(false);
  let page = $state(1);
  let total = $state(0);
  let hasMore = $state(false);
  let items = $state<KeywordIdentifyItem[]>([]);
  let loading = $state(false);
  let loaded = $state(false);
  let error = $state<string | null>(null);
  let busy = $state(false);
  let chipsExpanded = $state(false);

  let config = $state<KeywordAutoConfig>({ keywords_list: [], low_keywords_list: [] });
  const picked = new SvelteSet<string>();

  const history = $derived(mode === 'history');
  const hitWordCounts = $derived.by(() => {
    // eslint-disable-next-line svelte/prefer-svelte-reactivity -- read-only Map built inside $derived.by
    const counts = new Map<string, number>();
    for (const item of items) {
      // eslint-disable-next-line svelte/prefer-svelte-reactivity -- local dedupe Set inside $derived.by
      const seen = new Set<string>();
      for (const kw of item.keywords ?? []) {
        const w = kw.trim();
        if (!w || seen.has(w)) continue;
        seen.add(w);
        counts.set(w, (counts.get(w) ?? 0) + 1);
      }
    }
    return counts;
  });
  const compareByHitThenName = (a: string, b: string): number => {
    const diff = (hitWordCounts.get(b) ?? 0) - (hitWordCounts.get(a) ?? 0);
    if (diff !== 0) return diff;
    return a.localeCompare(b, 'zh-CN');
  };
  const sortKeywords = (list: string[]): string[] =>
    [...new Set(list.map((k) => k.trim()).filter(Boolean))].sort(compareByHitThenName);
  const rawNormalKeywords = $derived(
    [...new Set(config.keywords_list.map((k) => k.trim()).filter(Boolean))],
  );
  const rawLowKeywords = $derived(
    [...new Set(config.low_keywords_list.map((k) => k.trim()).filter(Boolean))],
  );
  const normalKeywords = $derived([...rawNormalKeywords].sort(compareByHitThenName));
  const lowKeywords = $derived([...rawLowKeywords].sort(compareByHitThenName));
  const lowKeywordSet = $derived(new Set(rawLowKeywords));
  const allChipCount = $derived(normalKeywords.length + lowKeywords.length);
  const visibleNormalKeywords = $derived(
    chipsExpanded ? normalKeywords : normalKeywords.slice(0, MAX_VISIBLE_CHIPS),
  );
  const visibleLowKeywords = $derived(
    chipsExpanded
      ? lowKeywords
      : lowKeywords.slice(0, Math.max(0, MAX_VISIBLE_CHIPS - visibleNormalKeywords.length)),
  );
  const hasHiddenChips = $derived(!chipsExpanded && allChipCount > MAX_VISIBLE_CHIPS);

  const itemKey = (item: KeywordIdentifyItem): string =>
    `${item.item_type}:${item.thread_id}:${item.post_id}:${item.sub_post_id}`;

  const pickedItems = $derived(items.filter((item) => picked.has(itemKey(item))));
  const maxSelectableCount = $derived(Math.min(items.length, MAX_BATCH));
  const allPicked = $derived(items.length > 0 && pickedItems.length === maxSelectableCount);
  const somePicked = $derived(pickedItems.length > 0 && !allPicked);
  const forumLabel = $derived(fname ? forumTitle(fname) : '本吧');

  let listSeq = 0;
  let configSeq = 0;
  let lastFid = -1;
  let lastReload = -1;

  $effect(() => {
    const nextFid = fid;
    const nextReload = reload;
    untrack(() => {
      if (nextFid !== lastFid) {
        lastFid = nextFid;
        lastReload = nextReload;
        mode = 'pending';
        itemType = 0;
        keywordInput = '';
        appliedKeyword = '';
        page = 1;
        total = 0;
        hasMore = false;
        items = [];
        loaded = false;
        error = null;
        chipsExpanded = false;
        config = { keywords_list: [], low_keywords_list: [] };
        picked.clear();
        void loadConfig(nextFid);
        void loadList(1, nextFid);
        return;
      }
      if (nextReload !== lastReload) {
        lastReload = nextReload;
        void loadConfig(nextFid);
        void loadList(page, nextFid);
      }
    });
  });

  async function loadConfig(targetFid = fid) {
    if (!targetFid || targetFid <= 0) return;
    const mySeq = ++configSeq;
    try {
      const res = await api.getKeywordAutoConfig(targetFid);
      if (mySeq !== configSeq || targetFid !== fid) return;
      const nextConfig = {
        keywords_list: Array.isArray(res?.keywords_list) ? res.keywords_list : [],
        low_keywords_list: Array.isArray(res?.low_keywords_list) ? res.low_keywords_list : [],
      };
      config = nextConfig;
      if (mode === 'history' && !appliedKeyword.trim() && !userClearedKeyword) {
        const firstKw =
          nextConfig.keywords_list.find((k) => k.trim())?.trim() ??
          nextConfig.low_keywords_list.find((k) => k.trim())?.trim() ??
          '';
        if (firstKw) {
          keywordInput = firstKw;
          appliedKeyword = firstKw;
          void loadList(1, targetFid);
        }
      }
    } catch {
      // 敏感词配置属于快捷筛选增强，失败时不阻断结果列表
    }
  }

  async function loadList(targetPage = page, targetFid = fid) {
    if (!targetFid || targetFid <= 0) return;
    const mySeq = ++listSeq;
    const reqHistory = mode === 'history';
    const reqType = reqHistory && itemType === 2 ? 0 : itemType;
    const reqKeyword = appliedKeyword.trim();
    loading = true;
    error = null;
    try {
      const res = await api.listKeywordResults(targetFid, {
        page: targetPage,
        rn: PAGE_SIZE,
        item_type: reqType,
        keyword: reqKeyword,
        history: reqHistory,
        time_days: reqHistory ? timeDays : undefined,
      });
      if (mySeq !== listSeq || targetFid !== fid) return;
      const rows = Array.isArray(res?.items) ? res.items : [];
      items = rows;
      page = res?.page && res.page > 0 ? res.page : targetPage;
      hasMore = Boolean(res?.has_more);
      total = typeof res?.total === 'number' && Number.isFinite(res.total) ? res.total : rows.length;
      loaded = true;
      error = null;
      const present = new Set(rows.map(itemKey));
      for (const k of picked) {
        if (!present.has(k)) picked.delete(k);
      }
    } catch (e) {
      if (mySeq !== listSeq || targetFid !== fid) return;
      const msg = errorText(e);
      const forbidden =
        (e instanceof ApiError && e.status === 403) ||
        /权限不足|暂无权限|无权限|仅吧主|403/.test(msg);
      if (forbidden || items.length === 0) {
        items = [];
        total = 0;
        hasMore = false;
        loaded = false;
        picked.clear();
        if (msg) error = msg;
      } else if (msg) {
        error = msg;
        ui.toast(msg, 'danger');
      }
    } finally {
      if (mySeq === listSeq && targetFid === fid) loading = false;
    }
  }

  function switchMode(next: ModeKey) {
    if (next === mode) return;
    mode = next;
    page = 1;
    items = [];
    total = 0;
    hasMore = false;
    loaded = false;
    error = null;
    picked.clear();
    if (next === 'history') {
      userClearedKeyword = false;
      if (itemType === 2) itemType = 0;
      if (!appliedKeyword.trim()) {
        const firstKw = rawNormalKeywords[0] ?? rawLowKeywords[0] ?? '';
        if (firstKw) {
          keywordInput = firstKw;
          appliedKeyword = firstKw;
        }
      }
    }
    void loadList(1);
  }

  function switchType(next: ItemTypeFilter) {
    if (next === itemType) return;
    itemType = next;
    page = 1;
    picked.clear();
    void loadList(1);
  }

  function switchTimeDays(next: TimeDays) {
    if (next === timeDays) return;
    timeDays = next;
    page = 1;
    picked.clear();
    void loadList(1);
  }

  function applyKeyword(raw: string, clearedByUser = false) {
    const next = raw.trim();
    userClearedKeyword = clearedByUser && !next;
    keywordInput = next;
    appliedKeyword = next;
    page = 1;
    picked.clear();
    void loadList(1);
  }

  function toggleChip(word: string) {
    if (appliedKeyword === word) applyKeyword('', true);
    else applyKeyword(word);
  }

  function clearKeyword() {
    if (!keywordInput && !appliedKeyword) return;
    applyKeyword('', true);
  }

  function handleSearchKeydown(event: KeyboardEvent) {
    if (event.key === 'Enter' && !isImeComposing(event)) {
      event.preventDefault();
      applyKeyword(keywordInput);
    }
  }

  function togglePick(item: KeywordIdentifyItem, checked: boolean) {
    const key = itemKey(item);
    if (!checked) {
      picked.delete(key);
      return;
    }
    if (picked.has(key)) return;
    if (picked.size >= MAX_BATCH) {
      ui.toast(`单批最多选择 ${MAX_BATCH} 条，请先处理当前已选条目`, 'info');
      return;
    }
    picked.add(key);
  }

  function togglePickAll(checked: boolean) {
    picked.clear();
    if (!checked) return;
    items.slice(0, MAX_BATCH).forEach((item) => picked.add(itemKey(item)));
    if (items.length > MAX_BATCH) {
      ui.toast(`已按单批上限选中前 ${MAX_BATCH} 条`, 'info');
    }
  }

  function goPage(nextPage: number) {
    if (nextPage < 1 || loading || busy) return;
    picked.clear();
    void loadList(nextPage);
  }

  function dealLabel(dealType: DealType): string {
    if (dealType === 1) return '忽略/放行';
    if (dealType === 2) return '警告';
    return '删除';
  }

  function itemTypeMeta(t: number): { label: string; cls: string } {
    if (t === 1) return { label: '主题帖', cls: 'bg-accent-soft text-accent-text' };
    if (t === 2) return { label: '回复', cls: 'bg-sunken text-ink-2' };
    if (t === 3) return { label: '楼中楼', cls: 'bg-sunken text-ink-3' };
    return { label: '内容', cls: 'bg-sunken text-ink-3' };
  }

  function historyDealMeta(item: KeywordIdentifyItem): { label: string; cls: string } {
    if (item.deal_type === 1) return { label: '已忽略/放行', cls: 'bg-ok-soft text-ok-text' };
    if (item.deal_type === 2) return { label: '已警告', cls: 'bg-warn-soft text-warn-text' };
    if (item.deal_type === 3) return { label: '已删除', cls: 'bg-danger-soft text-danger-text' };
    if (item.raw_deal_info.trim()) return { label: item.raw_deal_info.trim(), cls: 'bg-sunken text-ink-2' };
    return { label: '已处理', cls: 'bg-sunken text-ink-2' };
  }

  const PURE_DATE_RE = /^\d{4}-\d{2}-\d{2}$/;

  function formatCreateTime(raw: string): { short: string; full: string } {
    const trimmed = raw.trim();
    if (!trimmed) return { short: '', full: '' };
    if (PURE_DATE_RE.test(trimmed)) return { short: trimmed, full: trimmed };
    const value = /^\d+$/.test(trimmed) ? Number(trimmed) : trimmed;
    const short = timeAgo(value);
    const full = fullTime(value);
    return { short: short || trimmed, full: full || trimmed };
  }

  function authorAvatar(raw: string): string {
    const trimmed = raw.trim();
    if (!trimmed) return '';
    if (/^(https?:)?\/\//i.test(trimmed)) return imageUrl(trimmed);
    return portraitUrl(trimmed);
  }

  function openAuthor(item: KeywordIdentifyItem) {
    const target = item.author_portrait.trim() || item.author_name.trim();
    if (!target) {
      ui.toast('该条记录缺少作者标识', 'info');
      return;
    }
    data.seedUser({
      portrait: item.author_portrait.trim() || target,
      nick_name: item.author_name.trim() || undefined,
      avatar_url: authorAvatar(item.author_portrait) || undefined,
    });
    ui.openProfile(target);
  }

  function openItemThread(item: KeywordIdentifyItem) {
    if (!item.thread_id || item.thread_id <= 0) {
      ui.toast('该条记录缺少帖子 ID，无法跳转', 'info');
      return;
    }
    swrCache.seedThreadPreview({
      tid: item.thread_id,
      fid,
      fname,
      title: item.title || undefined,
      author_name: item.author_name || undefined,
      author_portrait: item.author_portrait || undefined,
      author_avatar: authorAvatar(item.author_portrait) || undefined,
    });
    workspace.openThread({
      tid: item.thread_id,
      fid,
      pid: item.post_id > 0 ? item.post_id : undefined,
      cid: item.sub_post_id > 0 ? item.sub_post_id : undefined,
      title: item.title || undefined,
    });
  }

  async function commitItems(targets: KeywordIdentifyItem[], dealType: DealType, isBatch: boolean) {
    if (busy || !targets.length) return;
    if (targets.length > MAX_BATCH) {
      ui.toast(`单批最多处理 ${MAX_BATCH} 条，请缩减选择后重试`, 'info');
      return;
    }

    let delReason: string | undefined;
    const label = dealLabel(dealType);
    const countText = isBatch ? `选中的 ${targets.length} 条内容` : '该条内容';
    const body =
      dealType === 1
        ? `确认将${countText}标记为忽略/放行？`
        : dealType === 2
          ? `确认向${countText}的作者发送警告？`
          : `确认从${forumLabel}删除${countText}？删除后如需恢复请前往回收站。`;

    const answer = await ui.ask({
      title: isBatch ? `批量${label} ${targets.length} 条？` : `${label}${countText}？`,
      body,
      okLabel: isBatch ? `全部${label}` : `确认${label}`,
      danger: dealType === 3,
      input:
        dealType === 3
          ? {
              label: '删帖理由（可选）',
              placeholder: '例如：广告引流 / 引战辱骂 / 违禁违规',
              maxLength: 100,
              presets: DELETE_REASON_PRESETS,
            }
          : undefined,
    });
    if (!answer.ok) return;
    const trimmedReason = answer.text?.trim() ?? '';
    if (dealType === 3 && trimmedReason) delReason = trimmedReason;

    const targetFid = fid;
    const targetMode = mode;
    const callFrom: 1 | 2 = history ? 2 : 1;
    busy = true;
    try {
      const res = await api.commitKeywordResults(targetFid, {
        deal_type: dealType,
        call_from: callFrom,
        items: targets.map((item) => ({
          item_type: item.item_type,
          thread_id: item.thread_id,
          post_id: item.post_id,
          sub_post_id: item.sub_post_id,
          keywords: item.keywords ?? [],
        })),
        ...(delReason ? { del_reason: delReason } : {}),
      });
      if (!res?.ok) {
        ui.toast(`处理未完全生效，请刷新后确认`, 'danger');
        return;
      }
      const processed = res.count || targets.length;
      ui.toast(`已${label} ${processed} 条内容`, 'success');
      if (targetFid === fid && targetMode === mode) {
        targets.forEach((item) => picked.delete(itemKey(item)));
        const nextPage =
          !history && targets.length >= items.length && page > 1 ? page - 1 : page;
        await loadList(nextPage, targetFid);
      }
    } catch (e) {
      const msg = errorText(e);
      if (msg) ui.toast(msg, 'danger');
    } finally {
      busy = false;
    }
  }
</script>

<div class="flex min-w-0 max-w-full flex-col" data-testid="forum-keywords">
  <!-- 顶部模式切换与刷新 -->
  <div class="flex flex-wrap items-center justify-between gap-2 border-b border-line px-4 py-3 max-md:px-3">
    <div class="flex min-w-0 flex-wrap items-center gap-2.5">
      <Segmented
        value={mode}
        options={MODE_OPTIONS}
        label="关键词识别视图"
        disabled={busy}
        onchange={switchMode}
      />
      {#if loaded}
        <span class="text-xs text-ink-3 tabular-nums" data-testid="kw-total">
          共 {total} 条
        </span>
      {/if}
    </div>
    <button
      type="button"
      class="btn btn-quiet h-8 shrink-0 gap-1.5 px-2.5 text-xs"
      disabled={loading || busy}
      aria-label="刷新列表"
      data-testid="kw-refresh-btn"
      onclick={() => {
        void loadConfig();
        void loadList(page);
      }}
    >
      <RefreshCw size={13} class={loading ? 'animate-spin' : ''} />
      <span>刷新</span>
    </button>
  </div>

  <!-- 筛选条：类型 + 搜索词 + 敏感词快捷芯片 -->
  <div class="flex min-w-0 flex-col gap-2.5 border-b border-line bg-sunken/30 px-4 py-3 max-md:px-3">
    <div class="flex min-w-0 flex-wrap items-center gap-2">
      <Segmented
        size="sm"
        value={itemType}
        options={history ? HISTORY_TYPE_OPTIONS : TYPE_OPTIONS}
        label="内容类型"
        disabled={busy}
        onchange={switchType}
      />
      {#if history}
        <Select
          class="h-8 shrink-0 px-2.5 text-xs max-md:h-9"
          ariaLabel="历史检索时间范围"
          title="历史检索时间范围"
          testId="kw-time-days-select"
          value={timeDays}
          options={TIME_DAYS_OPTIONS}
          disabled={busy}
          onchange={(v) => switchTimeDays(Number(v) as TimeDays)}
        />
      {/if}
      <div class="relative flex min-w-0 flex-1 basis-[190px] items-center gap-1.5">
        <div class="relative min-w-0 flex-1">
          <Search
            size={14}
            class="pointer-events-none absolute top-1/2 left-2.5 -translate-y-1/2 text-ink-3"
          />
          <input
            class="field h-8 w-full pr-8 pl-8 text-xs max-md:h-9"
            bind:value={keywordInput}
            placeholder="按关键词筛选…"
            aria-label="按关键词筛选"
            data-testid="kw-search-input"
            onkeydown={handleSearchKeydown}
          />
          {#if keywordInput || appliedKeyword}
            <button
              type="button"
              class="absolute top-1/2 right-1.5 flex size-6 -translate-y-1/2 items-center justify-center rounded-md text-ink-3 hover:bg-hover hover:text-ink"
              aria-label="清除关键词筛选"
              data-testid="kw-search-clear"
              onclick={clearKeyword}
            >
              <X size={13} />
            </button>
          {/if}
        </div>
        <button
          type="button"
          class="btn h-8 shrink-0 px-3 text-xs max-md:h-9"
          disabled={loading || busy}
          data-testid="kw-search-submit"
          onclick={() => applyKeyword(keywordInput)}
        >
          筛选
        </button>
      </div>
    </div>

    {#if allChipCount > 0}
      <div class="flex min-w-0 flex-wrap items-center gap-1.5 max-md:flex-nowrap max-md:overflow-x-auto max-md:pb-1" data-testid="kw-config-chips">
        <span class="inline-flex shrink-0 items-center gap-1 text-[11px] text-ink-3 whitespace-nowrap">
          <Filter size={11} />敏感词 · 常规词 {normalKeywords.length} · 低敏词 {lowKeywords.length}
        </span>
        {#each visibleNormalKeywords as word, __i (uniqueKey(`hi:${word}`, __i))}
          {const active = $derived(appliedKeyword === word)}
          <button
            type="button"
            class="inline-flex max-w-full shrink-0 items-center gap-1 rounded-full border px-2.5 py-0.5 text-[11.5px] whitespace-nowrap transition-colors {active
              ? 'border-danger bg-danger-soft font-medium text-danger-text'
              : 'border-line bg-panel text-ink-2 hover:border-danger/40 hover:bg-danger-soft/50 hover:text-danger-text'}"
            aria-pressed={active}
            onclick={() => toggleChip(word)}
          >
            <span class="size-1.5 shrink-0 rounded-full bg-danger"></span>
            <span class="truncate">{word}</span>
          </button>
        {/each}
        {#each visibleLowKeywords as word, __i (uniqueKey(`lo:${word}`, __i))}
          {const active = $derived(appliedKeyword === word)}
          <button
            type="button"
            class="inline-flex max-w-full shrink-0 items-center gap-1 rounded-full border px-2.5 py-0.5 text-[11.5px] whitespace-nowrap transition-colors {active
              ? 'border-warn bg-warn-soft font-medium text-warn-text'
              : 'border-line bg-panel text-ink-2 hover:border-warn/40 hover:bg-warn-soft/50 hover:text-warn-text'}"
            aria-pressed={active}
            onclick={() => toggleChip(word)}
          >
            <span class="size-1.5 shrink-0 rounded-full bg-warn"></span>
            <span class="truncate">{word}</span>
            <span class="shrink-0 text-[10px] opacity-75">低敏</span>
          </button>
        {/each}
        {#if hasHiddenChips}
          <button
            type="button"
            class="rounded-full px-2 py-0.5 text-[11px] font-medium text-accent-text hover:bg-accent-soft"
            onclick={() => (chipsExpanded = true)}
          >
            展开全部 {allChipCount} 个
          </button>
        {:else if chipsExpanded && allChipCount > MAX_VISIBLE_CHIPS}
          <button
            type="button"
            class="rounded-full px-2 py-0.5 text-[11px] font-medium text-ink-3 hover:bg-hover hover:text-ink"
            onclick={() => (chipsExpanded = false)}
          >
            收起
          </button>
        {/if}
      </div>
    {/if}
  </div>

  {#if !loaded}
    {#if error}
      <State title="关键词识别结果加载失败" text={error} retry={() => loadList(page)} />
    {:else}
      <State loading />
    {/if}
  {:else if error && !items.length}
    <State title="关键词识别结果加载失败" text={error} retry={() => loadList(page)} />
  {:else if !items.length}
    <State
      icon={history ? ShieldCheck : CheckCircle2}
      title={history ? '未检索到匹配的历史贴' : '暂无待处理关键词结果'}
      text={appliedKeyword || itemType !== 0 ? '可以尝试调整筛选条件后再查看。' : undefined}
    >
      {#if appliedKeyword || itemType !== 0}
        <button
          type="button"
          class="btn h-8 px-3 text-xs"
          onclick={() => {
            itemType = 0;
            applyKeyword('');
          }}
        >
          重置筛选
        </button>
      {/if}
    </State>
  {:else}
    {#if error}
      <div class="flex flex-wrap items-center justify-between gap-2 border-b border-line bg-danger-soft/60 px-4 py-2 text-xs text-danger-text max-md:px-3">
        <span class="min-w-0 break-words">{error}</span>
        <button type="button" class="btn h-7 shrink-0 px-2.5 text-xs" onclick={() => loadList(page)}>
          重试
        </button>
      </div>
    {/if}

    <!-- 多选与批量操作栏 -->
    <div
      class="sticky top-0 z-10 flex min-h-11 flex-wrap items-center gap-2 border-b border-line bg-panel px-4 py-2 text-xs max-md:px-3"
      data-testid="kw-batch-bar"
    >
      <label class="mr-auto flex min-h-7 shrink-0 items-center gap-2 text-ink-2">
        <input
          type="checkbox"
          checked={allPicked}
          indeterminate={somePicked}
          disabled={busy}
          aria-label="全选本页（最多 20 条）"
          onchange={(e) => togglePickAll(e.currentTarget.checked)}
        />
        <span class="tabular-nums">
          {#if pickedItems.length > 0}
            已选 <strong class="font-semibold text-ink">{pickedItems.length}</strong> / 最多 {MAX_BATCH} 条
          {:else}
            全选本页
          {/if}
        </span>
      </label>

      {#if pickedItems.length > 0}
        <div class="flex flex-wrap items-center gap-1.5">
          <button
            type="button"
            class="btn h-7 px-2.5 text-xs"
            disabled={busy}
            data-testid="kw-batch-pass"
            onclick={() => void commitItems(pickedItems, 1, true)}
          >
            忽略/放行
          </button>
          <button
            type="button"
            class="btn h-7 px-2.5 text-xs"
            disabled={busy}
            data-testid="kw-batch-warn"
            onclick={() => void commitItems(pickedItems, 2, true)}
          >
            <ShieldAlert size={13} />警告
          </button>
          <button
            type="button"
            class="btn btn-danger h-7 px-2.5 text-xs"
            disabled={busy}
            data-testid="kw-batch-delete"
            onclick={() => void commitItems(pickedItems, 3, true)}
          >
            <Trash2 size={13} />删除
          </button>
          <button
            type="button"
            class="btn btn-quiet h-7 px-2 text-xs text-ink-3"
            disabled={busy}
            onclick={() => picked.clear()}
          >
            取消
          </button>
        </div>
      {/if}
    </div>

    <!-- 结果列表 -->
    <ul class="divide-y divide-line transition-opacity {loading ? 'opacity-65' : ''}" data-testid="kw-list">
      {#each items as item, __i (uniqueKey(itemKey(item), __i))}
        {const key = $derived(itemKey(item))}
        {const checked = $derived(picked.has(key))}
        {const typeMeta = $derived(itemTypeMeta(item.item_type))}
        {const dealMeta = $derived(historyDealMeta(item))}
        {const created = $derived(formatCreateTime(item.create_time))}
        {const authorName = $derived(item.author_name?.trim() || '未知用户')}
        <li
          class="flex min-w-0 items-start gap-2.5 px-4 py-3.5 transition-colors hover:bg-hover/35 max-md:px-3 {checked ? 'bg-accent-soft/25' : ''}"
          data-testid="kw-item"
        >
          <label class="-m-2 shrink-0 p-2 pt-2.5">
            <input
              type="checkbox"
              {checked}
              disabled={busy}
              aria-label="选择 {authorName} 的内容"
              onchange={(e) => togglePick(item, e.currentTarget.checked)}
            />
          </label>

          <div class="min-w-0 flex-1">
            <!-- 头部：作者、时间、类型标签、历史状态 -->
            <div class="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1.5">
              <button
                type="button"
                class="flex min-w-0 items-center gap-1.5 rounded-full text-left hover:text-accent-text"
                onclick={() => openAuthor(item)}
              >
                <Avatar src={authorAvatar(item.author_portrait)} name={authorName} size={24} />
                <span class="max-w-[160px] truncate text-xs font-medium text-ink">{authorName}</span>
              </button>

              <span class="inline-flex h-5 shrink-0 items-center rounded-md px-1.5 text-[11px] font-medium {typeMeta.cls}">
                {typeMeta.label}
              </span>

              {#if history}
                <span class="inline-flex h-5 shrink-0 items-center rounded-md px-1.5 text-[11px] font-medium {dealMeta.cls}">
                  {dealMeta.label}
                </span>
              {/if}

              {#if created.short}
                <time
                  class="ml-auto shrink-0 text-[11px] text-ink-3 tabular-nums"
                  title={created.full}
                >
                  {created.short}
                </time>
              {/if}
            </div>

            <!-- 命中关键词徽章 -->
            {#if item.keywords?.length}
              {const sortedItemKeywords = $derived(sortKeywords(item.keywords))}
              <div class="mt-2 flex flex-wrap items-center gap-1.5">
                {#each sortedItemKeywords as kw, __k (uniqueKey(kw, __k))}
                  {const isLow = $derived(lowKeywordSet.has(kw.trim()))}
                  <span
                    class="inline-flex max-w-full items-center gap-1 rounded-full px-2 py-0.5 text-[11px] font-medium break-all {isLow
                      ? 'bg-warn-soft text-warn-text'
                      : 'bg-danger-soft text-danger-text'}"
                  >
                    命中：{kw}
                  </span>
                {/each}
              </div>
            {/if}

            <!-- 标题与正文预览：点击应用内看帖 -->
            <button
              type="button"
              class="mt-2 block w-full min-w-0 rounded-lg bg-sunken/45 px-3 py-2 text-left transition-colors hover:bg-hover"
              onclick={() => openItemThread(item)}
            >
              {#if item.title}
                <p class="line-clamp-2 text-[13.5px] leading-snug font-semibold break-words text-ink">
                  {item.title}
                </p>
              {/if}
              {#if item.content}
                <p class="{item.title ? 'mt-1' : ''} line-clamp-3 text-xs leading-relaxed break-words whitespace-pre-wrap text-ink-2">
                  {item.content}
                </p>
              {:else if !item.title}
                <p class="text-xs text-ink-3">（点击查看原帖详情）</p>
              {/if}
            </button>

            <!-- 历史操作人信息 -->
            {#if history && (item.operator_name || item.raw_deal_info)}
              <p class="mt-1.5 flex flex-wrap items-center gap-x-2 gap-y-0.5 text-[11px] text-ink-3">
                {#if item.operator_name}
                  <span>操作人：<span class="font-medium text-ink-2">{item.operator_name}</span></span>
                {/if}
                {#if item.raw_deal_info && item.raw_deal_info.trim() !== dealMeta.label}
                  <span class="break-words">{item.raw_deal_info}</span>
                {/if}
              </p>
            {/if}

            <!-- 单条操作栏 -->
            <div class="mt-2.5 flex flex-wrap items-center justify-between gap-2">
              <div class="flex flex-wrap items-center gap-1.5">
                <button
                  type="button"
                  class="btn h-7 px-2.5 text-xs"
                  disabled={busy}
                  data-testid="kw-act-pass"
                  onclick={() => void commitItems([item], 1, false)}
                >
                  忽略/放行
                </button>
                <button
                  type="button"
                  class="btn h-7 px-2.5 text-xs"
                  disabled={busy}
                  data-testid="kw-act-warn"
                  onclick={() => void commitItems([item], 2, false)}
                >
                  <ShieldAlert size={13} />警告
                </button>
                <button
                  type="button"
                  class="btn btn-quiet h-7 px-2.5 text-xs text-danger-text hover:bg-danger-soft"
                  disabled={busy}
                  data-testid="kw-act-delete"
                  onclick={() => void commitItems([item], 3, false)}
                >
                  <Trash2 size={13} />删除
                </button>
              </div>
              <button
                type="button"
                class="inline-flex h-7 shrink-0 items-center gap-1 rounded-md px-2 text-xs font-medium text-accent-text hover:bg-accent-soft"
                onclick={() => openItemThread(item)}
              >
                <span>查看原帖</span>
                <ExternalLink size={12} />
              </button>
            </div>
          </div>
        </li>
      {/each}
    </ul>

    <!-- 分页 -->
    <div
      class="flex flex-wrap items-center justify-between gap-2 border-t border-line px-4 py-3 text-xs max-md:px-3"
      data-testid="kw-pagination"
    >
      <span class="text-ink-3 tabular-nums">第 {page} 页 · 共 {total} 条</span>
      <div class="flex items-center gap-2">
        <button
          type="button"
          class="btn h-8 px-3 text-xs"
          disabled={page <= 1 || loading || busy}
          data-testid="kw-prev-page"
          onclick={() => goPage(page - 1)}
        >
          上一页
        </button>
        <button
          type="button"
          class="btn h-8 px-3 text-xs"
          disabled={!hasMore || loading || busy}
          data-testid="kw-next-page"
          onclick={() => goPage(page + 1)}
        >
          下一页
        </button>
      </div>
    </div>
  {/if}
</div>
