<script module lang="ts">
  import { api } from '$lib/api';
  import { data } from '$lib/stores/data.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import type { PersonalizedFeedItem } from '$lib/types';
  import { formatActionError } from '$lib/utils/error';
  import { forumTitle } from '$lib/utils/format';
  import { imageUrl } from '$lib/utils/links';

  /** 本次会话里的操作结果，按账号隔开，换号后不会串 */
  const marks = $state({
    follow: {} as Record<string, boolean>,
    followBusy: {} as Record<string, boolean>,
    broken: {} as Record<string, boolean>,
  });

  const followedFids = $derived(
    new Set([
      ...data.forums.value.map((f) => Number(f.fid)),
      ...(data.signForums?.forums ?? []).map((f) => Number(f.fid)),
    ]),
  );

  const markKey = (id: number) => `${data.defaultAccount?.id ?? 'guest'}:${id}`;

  export function isImageBroken(url: string): boolean {
    return Boolean(marks.broken[url]);
  }

  export function markImageBroken(url: string): void {
    marks.broken[url] = true;
  }

  const usableImages = (item: PersonalizedFeedItem) =>
    [...new Set(item.images.map((raw) => imageUrl(raw)))].filter((url) => url && !marks.broken[url]);

  function requireAccount(message: string): string | null {
    const id = data.defaultAccount?.id;
    if (id) return id;
    ui.toast(message, 'info');
    ui.openLogin();
    return null;
  }

  function openCardAuthor(item: PersonalizedFeedItem) {
    const id = item.author_portrait || item.author_name;
    if (!id) return;
    if (item.author_portrait) {
      data.seedUser({
        portrait: item.author_portrait,
        nick_name: item.author_name,
        avatar_url: item.author_avatar,
      });
    }
    ui.openProfile(id);
  }

  async function followCardForum(item: PersonalizedFeedItem) {
    const accountId = requireAccount('请先登录贴吧账号后再关注贴吧');
    if (!accountId) return;
    const key = markKey(item.fid);
    if (marks.followBusy[key] || marks.follow[key]) return;
    marks.followBusy[key] = true;
    marks.follow[key] = true;
    try {
      const res = await api.setForumFollow(item.fid, {
        account_id: accountId,
        fname: item.fname.replace(/吧$/, ''),
        follow: true,
      });
      if (!res.followed) delete marks.follow[key];
      ui.toast(res.message || `已关注 ${forumTitle(item.fname)}`, res.followed ? 'success' : 'info');
      void data.forums.load();
      void data.loadSignForums(true);
    } catch (e) {
      delete marks.follow[key];
      ui.toast(formatActionError('关注失败', e), 'danger');
    } finally {
      delete marks.followBusy[key];
    }
  }
</script>

<script lang="ts">
  import MessageSquare from 'lucide-svelte/icons/message-square';
  import Plus from 'lucide-svelte/icons/plus';
  import Share2 from 'lucide-svelte/icons/share-2';
  import ThumbsUp from 'lucide-svelte/icons/thumbs-up';
  import X from 'lucide-svelte/icons/x';
  import { copyText } from '$lib/actions';
  import RichText from '$lib/components/browse/RichText.svelte';
  import Avatar from '$lib/components/ui/Avatar.svelte';
  import { agree } from '$lib/stores/agree.svelte';
  import { readingPrefs } from '$lib/stores/prefs.svelte';
  import { swrCache } from '$lib/stores/swr-cache';
  import { workspace } from '$lib/stores/workspace.svelte';
  import { uniqueKey } from '$lib/utils/dedupe';
  import { countText, displayName, hasInvisibleNickname, timeAgo } from '$lib/utils/format';
  import { isImeComposing } from '$lib/utils/keyboard';
  import { webUrl } from '$lib/utils/links';
  import { prefetchOnIntent } from '$lib/utils/prefetch';
  import {
    MAX_IMAGES,
    cleanText,
    excerptOf,
    forumStats,
    tap,
    type FeedCardOptions,
  } from './home-helpers';

  let {
    item,
    options = {},
    onOpenForum,
    onOpenThread,
    onPrefetchThread,
  }: {
    item: PersonalizedFeedItem;
    options?: FeedCardOptions;
    onOpenForum: (item: PersonalizedFeedItem) => void;
    onOpenThread: (item: PersonalizedFeedItem, focusReplies?: boolean) => void;
    onPrefetchThread?: (item: PersonalizedFeedItem) => void;
  } = $props();

  const facts = $derived.by(() => {
    const images = usableImages(item);
    const authorBrief = { nick_name: item.author_name, portrait: item.author_portrait };
    const authorInvisible = hasInvisibleNickname(authorBrief);
    return {
      images,
      shown: images.slice(0, MAX_IMAGES),
      title: cleanText(item.title) || '（无标题）',
      excerpt: excerptOf(item),
      stats: options.byline ? '' : forumStats(item),
      author: item.author_name ? displayName(authorBrief) : '贴吧用户',
      authorInvisible,
      time: timeAgo(item.last_time || item.create_time),
      forumName: item.fname ? forumTitle(item.fname) : '贴吧',
      agreed: agree.isAgreed(item.tid),
      agreeNum: agree.countOf(item.tid, item.agree_num),
      justFollowed: marks.follow[markKey(item.fid)] ?? false,
      canFollow: item.fid > 0 && Boolean(item.fname) && !item.is_forum_followed && !followedFids.has(item.fid),
    };
  });
</script>

{#snippet cardAction(label: string, text: string, Icon: typeof Share2, run: () => void, pressed?: boolean)}
  <button
    type="button"
    class="inline-flex h-10 min-w-0 items-center justify-center gap-1.5 text-xs tabular-nums transition-colors hover:text-accent-text active:scale-95 {pressed
      ? 'font-semibold text-accent-text'
      : 'text-ink-2'}"
    aria-label={label}
    aria-pressed={pressed}
    onclick={tap(run)}
  >
    <Icon size={17} strokeWidth={1.8} class={pressed ? 'fill-current/20' : ''} />
    <span class="truncate">{text}</span>
  </button>
{/snippet}

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
<article
  class="group cursor-pointer rounded-2xl bg-panel px-4 pt-3.5 shadow-[0_1px_2px_rgb(20_32_56/0.04)] max-md:rounded-xl max-md:px-3.5 max-md:pt-3"
  data-testid="feed-card"
  {@attach prefetchOnIntent(() => onPrefetchThread?.(item))}
  onclick={(e) => {
    if (window.getSelection()?.toString()) return;
    if ((e.target as HTMLElement | null)?.closest('button, a, input, textarea, select, [data-no-card-open]')) return;
    onOpenThread(item);
  }}
>
  <div class="flex items-center gap-2.5">
    <button
      type="button"
      class="shrink-0 rounded-lg transition-opacity hover:opacity-85"
      aria-label="进入{facts.forumName}"
      onclick={tap(() => onOpenForum(item))}
      {@attach prefetchOnIntent(() => swrCache.prefetchForum(item.fid))}
    >
      <Avatar src={item.forum_avatar} name={facts.forumName} seed={item.fname} size={36} square />
    </button>
    <div class="min-w-0 flex-1">
      <button
        type="button"
        class="relative block max-w-full truncate text-left text-sm leading-5 font-semibold text-ink hover:text-accent-text max-md:before:absolute max-md:before:-inset-y-2 max-md:before:inset-x-0 pointer-coarse:before:absolute pointer-coarse:before:-inset-y-2 pointer-coarse:before:inset-x-0"
        onclick={tap(() => onOpenForum(item))}
        {@attach prefetchOnIntent(() => swrCache.prefetchForum(item.fid))}
      >
        {facts.forumName}
      </button>
      {#if facts.stats}
        <p class="truncate text-[11px] leading-4 text-ink-3 tabular-nums">{facts.stats}</p>
      {:else}
        <p class="flex min-w-0 items-center gap-1 text-[11px] leading-4 text-ink-3 tabular-nums">
          <button type="button" class="relative min-w-0 truncate hover:text-ink max-md:before:absolute max-md:before:-inset-y-2.5 max-md:before:inset-x-0 pointer-coarse:before:absolute pointer-coarse:before:-inset-y-2.5 pointer-coarse:before:inset-x-0" onclick={tap(() => openCardAuthor(item))}>{facts.author}</button>
          {#if facts.authorInvisible}
            <span class="inline-flex h-4 shrink-0 items-center rounded-full bg-warn-soft px-1.5 text-[10px] leading-none font-medium whitespace-nowrap text-warn-text">隐形昵称</span>
          {/if}
          {#if facts.time}<span class="shrink-0">· {facts.time}</span>{/if}
        </p>
      {/if}
    </div>
    {#if facts.justFollowed}
      <span class="inline-flex h-7 shrink-0 items-center rounded-full bg-sunken px-3 text-xs text-ink-3" data-testid="feed-followed">已关注</span>
    {:else if facts.canFollow}
      <button
        type="button"
        class="relative inline-flex h-7 shrink-0 items-center gap-0.5 rounded-full bg-accent-soft px-3 text-xs font-medium text-accent-text transition-opacity before:absolute before:-inset-y-1.5 before:inset-x-0 hover:opacity-85"
        data-testid="feed-follow-btn"
        aria-label="关注{facts.forumName}"
        onclick={tap(() => void followCardForum(item))}
      >
        <Plus size={13} strokeWidth={2.4} />关注
      </button>
    {/if}
    {#if options.onhide}
      <button
        type="button"
        class="relative inline-flex size-8 shrink-0 items-center justify-center rounded-full text-ink-3 transition-colors hover:bg-hover hover:text-ink max-md:size-9 pointer-coarse:size-9"
        data-testid="feed-hide-btn"
        aria-label="不看这条推荐"
        title="不看这条推荐"
        onclick={tap(() => options.onhide?.(item))}
      >
        <X size={16} />
      </button>
    {/if}
  </div>

  <!-- 标题与正文摘要（整卡点击已提升至 article，这里保留键盘无障碍进入） -->
  <div
    role="button"
    tabindex="0"
    class="mt-2.5 block w-full text-left"
    onkeydown={(e) => {
      if (e.target !== e.currentTarget || isImeComposing(e)) return;
      if (e.key === 'Enter' || e.key === ' ') {
        e.preventDefault();
        onOpenThread(item);
      }
    }}
  >
    <h3
      class="text-[length:var(--read-font-size,13.5px)] leading-[1.4] font-semibold break-words transition-colors group-hover:text-accent-text {readingPrefs.isRead(
        item.tid,
      )
        ? 'text-ink-2'
        : 'text-ink'}"
    >
      {#if item.is_good}<span class="mr-1 inline-flex items-center rounded-sm bg-warn-soft px-1.5 py-0.5 align-middle text-[10px] leading-none font-semibold text-warn-text">精</span>{/if}<RichText text={facts.title} />
    </h3>
    {#if facts.excerpt}
      <p class="mt-1 line-clamp-3 text-[length:var(--read-sub-size,12px)] leading-[1.45] break-words text-ink-2">
        <RichText text={facts.excerpt} />
      </p>
    {/if}
  </div>

  {#if facts.shown.length === 1}
    <!-- 高度先占好，图片加载出来时列表不会跳 -->
    <button
      type="button"
      class="mt-2.5 block w-fit max-w-full min-w-32 overflow-hidden rounded-xl border border-line/60 bg-sunken {ui.shortViewport ? 'h-32' : 'h-48 sm:h-56'}"
      aria-label="查看大图"
      onclick={tap(() => (ui.lightbox = { images: facts.images, index: 0 }))}
    >
      <img
        src={facts.shown[0]}
        alt=""
        loading="lazy"
        decoding="async"
        referrerpolicy="no-referrer"
        class="h-full w-auto max-w-full min-w-32 object-cover"
        onerror={() => markImageBroken(facts.shown[0])}
      />
    </button>
  {:else if facts.shown.length > 1}
    <div class="mt-2.5 grid grid-cols-3 gap-1.5 {ui.shortViewport ? 'max-w-[340px]' : 'max-w-[560px]'}">
      {#each facts.shown as url, i (uniqueKey(url, i))}
        <button
          type="button"
          class="relative aspect-square min-w-0 overflow-hidden rounded-xl border border-line/60 bg-sunken"
          aria-label="查看第 {i + 1} 张图"
          onclick={tap(() => (ui.lightbox = { images: facts.images, index: i }))}
        >
          <img
            src={url}
            alt=""
            loading="lazy"
            decoding="async"
            referrerpolicy="no-referrer"
            class="absolute inset-0 size-full object-cover"
            onerror={() => markImageBroken(url)}
          />
          {#if i === facts.shown.length - 1 && facts.images.length > facts.shown.length}
            <span class="absolute right-1.5 bottom-1.5 rounded-md bg-black/60 px-1.5 text-xs text-white tabular-nums">+{facts.images.length - facts.shown.length}</span>
          {/if}
        </button>
      {/each}
    </div>
  {/if}

  {#if item.hot_topic_name && !options.plain}
    <button
      type="button"
      class="mt-2.5 flex h-8 w-fit max-w-full items-center rounded-full bg-warn-soft px-3 text-xs font-medium text-warn-text transition-opacity hover:opacity-85"
      data-testid="feed-hot-topic"
      onclick={tap(() =>
        workspace.openHotTopic({
          name: item.hot_topic_name,
          topicId: item.hot_topic_id,
          rank: item.hot_topic_rank,
          tag: item.hot_topic_tag,
        }),
      )}
    >
      <span class="truncate">🔥 热点{item.hot_topic_rank > 0 ? `TOP${item.hot_topic_rank}` : ''} | {item.hot_topic_name}{item.hot_topic_tag ? ` · ${item.hot_topic_tag}` : ''}</span>
    </button>
  {/if}

  <div class="mt-2 grid grid-cols-3" data-testid="feed-card-actions">
    {@render cardAction('复制帖子链接', item.share_num > 0 ? countText(item.share_num) : '分享', Share2, () =>
      void copyText(webUrl.thread(item.tid), '已复制帖子链接'),
    )}
    {@render cardAction(`查看回复，共 ${item.reply_num} 条`, item.reply_num > 0 ? countText(item.reply_num) : '回复', MessageSquare, () =>
      onOpenThread(item, true),
    )}
    {@render cardAction(
      facts.agreed ? '取消点赞' : '点赞',
      facts.agreeNum > 0 ? countText(facts.agreeNum) : '点赞',
      ThumbsUp,
      () => void agree.toggle({ tid: item.tid, fid: item.fid, agreeNum: item.agree_num }),
      facts.agreed,
    )}
  </div>
</article>
