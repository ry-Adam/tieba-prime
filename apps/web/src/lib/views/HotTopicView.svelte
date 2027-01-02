<script lang="ts">
  import { tick, untrack } from 'svelte';
  import { uniqueKey } from '$lib/utils/dedupe';
  import ArrowLeft from 'lucide-svelte/icons/arrow-left';
  import Sparkles from 'lucide-svelte/icons/sparkles';
  import ChevronRight from 'lucide-svelte/icons/chevron-right';
  import LoaderCircle from 'lucide-svelte/icons/loader-circle';
  import Search from 'lucide-svelte/icons/search';
  import { api } from '$lib/api';
  import { formatActionError } from '$lib/utils/error';
  import Avatar from '$lib/components/ui/Avatar.svelte';
  import PullToRefresh from '$lib/components/ui/PullToRefresh.svelte';
  import State from '$lib/components/ui/State.svelte';
  import { data } from '$lib/stores/data.svelte';
  import { swrCache } from '$lib/stores/swr-cache';
  import { ui } from '$lib/stores/ui.svelte';
  import { workspace, type TopicTab } from '$lib/stores/workspace.svelte';
  import type { ForumSearchItem, HotTopicDetail, HotTopicItem, PersonalizedFeedItem } from '$lib/types';
  import { countText, forumTitle } from '$lib/utils/format';
  import { imageUrl } from '$lib/utils/links';
  import { feedCard } from './HomeView.svelte';

  let { tab }: { tab: TopicTab } = $props();

  /** 相关吧插在前几条讨论之后，否则会被不断加载的帖子推得看不到 */
  const FORUMS_AFTER = 3;
  const FORUMS_PREVIEW = 4;

  let detail = $state<HotTopicItem | null>(null);
  let threads = $state<PersonalizedFeedItem[]>([]);
  let forums = $state<ForumSearchItem[]>([]);
  let page = $state(1);
  let hasMore = $state(false);
  let loading = $state(true);
  let refreshing = $state(false);
  let loadingMore = $state(false);
  let error = $state<string | null>(null);
  let moreError = $state<string | null>(null);
  let showAllForums = $state(false);
  let brokenCover = $state('');
  let scrolled = $state(false);
  let scroller = $state<HTMLElement>();
  let sentinel = $state<HTMLElement>();
  let seq = 0;
  let autoFillRounds = 0;

  // 先用榜单带过来的信息撑起头图，详情到了再逐项替换
  const name = $derived(detail?.topic_name || tab.topicName);
  const rank = $derived(detail?.rank || tab.rank || 0);
  const heat = $derived(detail?.heat_score || tab.heatScore || 0);
  const discuss = $derived(detail?.discuss_num || tab.discussNum || 0);
  const desc = $derived(detail?.topic_desc || tab.desc || '');
  const tag = $derived(detail?.tag || tab.tag || '');
  const cover = $derived(imageUrl(detail?.cover_url || tab.coverUrl));
  const heatText = $derived(heat > 0 ? countText(heat) : '');
  const discussText = $derived(discuss > 0 ? countText(discuss) : '');
  const facts = $derived(
    [
      `🔥 热点${rank > 0 ? `TOP${rank}` : ''}`,
      heatText ? `热度 ${heatText}` : '',
      discussText && discussText !== heatText ? `讨论 ${discussText}` : '',
    ].filter(Boolean),
  );
  const shownForums = $derived(showAllForums ? forums : forums.slice(0, FORUMS_PREVIEW));

  /** 同一条内容可能既是置顶又在列表里，按编号只留第一条 */
  function uniqueBy<T>(list: T[], key: (item: T) => number | string): T[] {
    // eslint-disable-next-line svelte/prefer-svelte-reactivity -- local dedupe Set inside pure helper
    const seen = new Set<number | string>();
    return list.filter((item) => !seen.has(key(item)) && Boolean(seen.add(key(item))));
  }

  async function fetchPage(n: number, forceRefresh = false) {
    const res = await api.hotTopicDetail({ name: tab.topicName, topicId: tab.topicId, page: n, forceRefresh });
    return {
      ...res,
      threads: uniqueBy(res.threads, (t) => t.tid),
      related_forums: uniqueBy(res.related_forums, (f) => f.fid || f.fname),
    };
  }

  async function load(refresh = false) {
    const mine = ++seq;
    error = null;
    moreError = null;
    loadingMore = false;
    const memo = `topic:${tab.topicId || tab.topicName}`;
    const cached = threads.length ? null : swrCache.peek<HotTopicDetail>(memo);
    if (cached) {
      detail = cached.topic;
      threads = cached.threads;
      forums = cached.related_forums;
      hasMore = cached.has_more;
    }
    loading = threads.length === 0;
    refreshing = refresh;
    try {
      // 排名与热度取自榜单，刷新时并行更新榜单与讨论；榜单失败不影响看讨论
      const [, res] = await Promise.all([
        refresh ? api.hotTopics({ forceRefresh: true }).catch(() => {}) : Promise.resolve(),
        fetchPage(1, refresh),
      ]);
      if (mine !== seq) return;
      detail = res.topic;
      threads = res.threads;
      forums = res.related_forums;
      swrCache.stash(memo, res);
      page = 1;
      hasMore = res.has_more;
      autoFillRounds = 0;
      if (refresh) scroller?.scrollTo({ top: 0, behavior: 'smooth' });
      if (res.has_more) {
        void tick().then(() => {
          if (mine !== seq || !scroller || loading || loadingMore || !hasMore) return;
          if (scroller.scrollHeight <= scroller.clientHeight + 80 && autoFillRounds < 3) {
            autoFillRounds += 1;
            void loadMore();
          }
        });
      }
    } catch (e) {
      if (mine !== seq) return;
      const message = formatActionError('话题加载失败', e);
      if (threads.length > 0) ui.toast(message, 'danger');
      else error = message;
    } finally {
      if (mine === seq) {
        loading = false;
        refreshing = false;
      }
    }
  }

  async function loadMore() {
    if (loading || refreshing || loadingMore || !hasMore) return;
    const mine = seq;
    loadingMore = true;
    moreError = null;
    try {
      const res = await fetchPage(page + 1);
      if (mine !== seq) return;
      const seen = new Set(threads.map((t) => t.tid));
      const fresh = res.threads.filter((t) => !seen.has(t.tid));
      threads = [...threads, ...fresh];
      page += 1;
      hasMore = res.has_more && fresh.length > 0;
      if (hasMore && autoFillRounds < 3) {
        void tick().then(() => {
          if (mine !== seq || !scroller || loading || loadingMore || !hasMore) return;
          if (scroller.scrollHeight <= scroller.clientHeight + 80) {
            autoFillRounds += 1;
            void loadMore();
          }
        });
      }
    } catch (e) {
      if (mine === seq) moreError = formatActionError('加载失败', e);
    } finally {
      if (mine === seq) loadingMore = false;
    }
  }

  $effect(() => {
    void tab.id;
    untrack(() => void load());
  });

  $effect(() => {
    const root = scroller;
    const el = sentinel;
    if (!root || !el) return;
    const observer = new IntersectionObserver(
      (entries) => {
        if (!moreError && entries.some((entry) => entry.isIntersecting)) void loadMore();
      },
      { root, rootMargin: '280px 0px' },
    );
    observer.observe(el);
    return () => observer.disconnect();
  });

  function openSearch() {
    data.setSearchForumScope(null);
    data.searchQuery = name;
    workspace.openPage('search');
  }

  function openForum(forum: ForumSearchItem) {
    if (!forum.fid) return;
    swrCache.seedForumPreview({
      fid: forum.fid,
      fname: forum.fname,
      avatar_url: forum.avatar_url,
      member_num: forum.member_num,
      post_num: forum.post_num,
      slogan: forum.slogan,
    });
    data.seedForum({ fid: forum.fid, fname: forum.fname, avatar_url: forum.avatar_url });
    data.recordForumVisit({ fid: forum.fid, fname: forum.fname, avatar: forum.avatar_url });
    workspace.openForum(forum.fid, forum.fname);
  }

  function forumLine(forum: ForumSearchItem): string {
    const stats = [
      forum.member_num > 0 ? `关注 ${countText(forum.member_num)}` : '',
      forum.post_num > 0 ? `贴子 ${countText(forum.post_num)}` : '',
    ].filter(Boolean);
    return stats.join(' · ');
  }
</script>

{#snippet navButton(label: string, Icon: typeof Search, run: () => void, testId: string, spin = false)}
  <button
    type="button"
    class="inline-flex size-10 shrink-0 items-center justify-center rounded-full text-white transition-colors hover:bg-white/15 disabled:opacity-70"
    aria-label={label}
    title={label}
    data-testid={testId}
    disabled={spin}
    onclick={run}
  >
    <Icon size={20} class={spin ? 'animate-spin' : ''} />
  </button>
{/snippet}

{#snippet relatedForums()}
  <section class="rounded-2xl bg-panel p-4 shadow-[0_1px_2px_rgb(20_32_56/0.04)] max-md:rounded-xl max-md:px-3.5" data-testid="topic-related-forums">
    <h2 class="text-base font-semibold text-ink">热点讨论吧</h2>
    <ul class="mt-1.5">
      {#each shownForums as forum, __i (uniqueKey(forum.fid || forum.fname, __i))}
        {const line = $derived(forumLine(forum))}
        <li class="flex items-center gap-3 py-2">
          <Avatar src={forum.avatar_url} name={forumTitle(forum.fname)} seed={forum.fname} size={42} square />
          <div class="min-w-0 flex-1">
            <p class="truncate text-sm font-semibold text-ink">{forumTitle(forum.fname)}</p>
            {#if forum.slogan}<p class="truncate text-xs text-ink-2">{forum.slogan}</p>{/if}
            {#if line}<p class="truncate text-[11px] leading-4 text-ink-3 tabular-nums">{line}</p>{/if}
          </div>
          <button
            type="button"
            class="inline-flex h-8 shrink-0 items-center rounded-full bg-accent-soft px-4 text-xs font-medium text-accent-text transition-opacity hover:opacity-85 max-md:min-h-9 pointer-coarse:min-h-9"
            aria-label="进入{forumTitle(forum.fname)}"
            onclick={() => openForum(forum)}
          >
            进吧
          </button>
        </li>
      {/each}
    </ul>
    {#if forums.length > FORUMS_PREVIEW}
      <button type="button" class="mt-1 h-8 w-full text-xs text-ink-3 hover:text-ink max-md:min-h-9 pointer-coarse:min-h-9" onclick={() => (showAllForums = !showAllForums)}>
        {showAllForums ? '收起' : `查看全部 ${forums.length} 个吧`}
      </button>
    {/if}
  </section>
{/snippet}

<PullToRefresh
  bind:scroller
  class="scroll-y h-full bg-bg"
  data-testid="hot-topic-view"
  onscroll={() => (scrolled = (scroller?.scrollTop ?? 0) > 72)}
  onRefresh={() => load(true)}
>
  <!-- 顶栏始终吸顶：在头图上透明，滑过标题后换成实底并带上话题名 -->
  <nav
    class="sticky top-0 z-20 -mb-[calc(3rem+env(safe-area-inset-top,0px))] flex min-h-12 items-center gap-1 px-2 pt-[env(safe-area-inset-top,0px)] pr-[max(0.5rem,env(safe-area-inset-right,0px))] pl-[max(0.5rem,env(safe-area-inset-left,0px))] transition-colors {scrolled ? 'bg-[#3a1c10]' : ''}"
    aria-label="话题页"
  >
    {@render navButton('返回', ArrowLeft, () => void workspace.back(), 'topic-back-btn')}
    <span class="min-w-0 flex-1 truncate text-base font-semibold text-white transition-opacity {scrolled ? '' : 'opacity-0'}" aria-hidden="true">#{name}#</span>
    {@render navButton('搜索这个话题', Search, openSearch, 'topic-search-btn')}
    {@render navButton('打开 AI 助手', Sparkles, () => (ui.assistantOpen = !ui.assistantOpen), 'topic-assistant-btn')}
  </nav>

  <header class="relative overflow-hidden bg-[linear-gradient(135deg,#7a3a1a_0%,#4a2212_52%,#24120b_100%)] text-white">
    {#if cover && brokenCover !== cover}
      <img
        src={cover}
        alt=""
        decoding="async"
        referrerpolicy="no-referrer"
        class="absolute inset-0 size-full scale-110 object-cover blur-md"
        onerror={() => (brokenCover = cover)}
      />
      <div class="absolute inset-0 bg-[linear-gradient(180deg,rgb(74_34_18/0.74)_0%,rgb(36_18_11/0.9)_100%)]"></div>
    {/if}
    <div class="relative mx-auto max-w-[820px] px-4 pt-[calc(3.75rem+env(safe-area-inset-top,0px))] pb-6 md:px-1">
      <h1 class="text-[22px] leading-8 font-bold break-words">#{name}#</h1>
      <p class="mt-2 flex flex-wrap items-center gap-x-1.5 gap-y-1 text-xs text-[#ffdcb0] tabular-nums">
        <span>{facts.join(' · ')}</span>
        {#if tag}<span class="rounded-sm bg-white/15 px-1.5 py-0.5 text-[10px] leading-none text-white">{tag}</span>{/if}
        <span aria-hidden="true">·</span>
        <button
          type="button"
          class="-my-2 inline-flex h-8 items-center font-medium text-white underline-offset-2 hover:underline max-md:min-h-9 pointer-coarse:min-h-9"
          data-testid="topic-full-list"
          onclick={() => workspace.openHome('hot')}
        >
          查看完整榜单<ChevronRight size={14} />
        </button>
      </p>
      {#if desc}<p class="mt-3 text-sm leading-relaxed break-words text-white/90">{desc}</p>{/if}
    </div>
  </header>

  <div class="mx-auto max-w-[820px] space-y-2.5 py-2.5 pb-8 max-md:space-y-2 max-md:px-2 max-md:py-2 max-md:pb-6">
    {#if threads.length > 0}
      <h2 class="px-1 pt-1 text-base font-semibold text-ink">热议讨论</h2>
      {#each threads as item, i (uniqueKey(item.tid, i))}
        {@render feedCard(item, { byline: true, plain: true })}
        {#if forums.length > 0 && i === Math.min(FORUMS_AFTER, threads.length) - 1}{@render relatedForums()}{/if}
      {/each}
      {#if hasMore}
        <div bind:this={sentinel} class="flex justify-center pt-2">
          <button
            type="button"
            class="btn h-9 min-w-[156px] rounded-full px-5 text-xs"
            data-testid="topic-load-more"
            disabled={loadingMore}
            onclick={() => void loadMore()}
          >
            {#if loadingMore}<LoaderCircle size={13} class="animate-spin" />{/if}
            {loadingMore ? '正在加载…' : moreError ? '加载失败，点击重试' : '加载更多讨论'}
          </button>
        </div>
      {:else}
        <p class="pt-3 text-center text-xs text-ink-3">没有更多讨论了</p>
      {/if}
    {:else if loading}
      <State loading />
    {:else}
      {#if forums.length > 0}{@render relatedForums()}{/if}
      <State
        title={error ? '话题加载失败' : '暂无讨论'}
        text={error ?? undefined}
        retry={() => void load(true)}
      >
        {#if !error && name}
          <button
            type="button"
            class="btn btn-primary gap-1.5"
            data-testid="hot-topic-search-fallback"
            onclick={openSearch}
          >
            <Search size={14} />去全站搜索此话题
          </button>
        {/if}
      </State>
    {/if}
  </div>
</PullToRefresh>
