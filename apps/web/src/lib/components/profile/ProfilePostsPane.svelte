<script lang="ts">
  import EyeOff from 'lucide-svelte/icons/eye-off';
  import type { ContentSnapshot } from '$lib/types';
  import { dedupeBy, uniqueKey } from '$lib/utils/dedupe';
  import { forumTitle, fullTime, timeAgo } from '$lib/utils/format';
  import ImageGrid from '../browse/ImageGrid.svelte';
  import State from '../ui/State.svelte';
  import { isReplyPost, postKey, timeOf, type PostFilter } from './profile-helpers';

  let {
    posts,
    postFilter = $bindable<PostFilter>('all'),
    postsLoaded,
    postsLoading,
    postsMore,
    postsError,
    hidesPosts,
    isSelf,
    recoveredCount,
    onLoadPosts,
    onOpenForum,
    onOpenSnapshot,
  }: {
    posts: ContentSnapshot[];
    postFilter: PostFilter;
    postsLoaded: boolean;
    postsLoading: boolean;
    postsMore: boolean;
    postsError: string | null;
    hidesPosts: boolean;
    isSelf: boolean;
    recoveredCount: number;
    onLoadPosts: (more?: boolean) => void;
    onOpenForum: (item: ContentSnapshot) => void;
    onOpenSnapshot: (item: ContentSnapshot) => void;
  } = $props();

  const shownPosts = $derived(
    dedupeBy(
      postFilter === 'all' ? posts : posts.filter((item) => isReplyPost(item) === (postFilter === 'reply')),
      postKey,
    ),
  );
</script>

<div class="flex items-center gap-1.5 px-4 pt-3" role="group" aria-label="贴子筛选">
  {#each [['all', '全部'], ['thread', '主题贴'], ['reply', '回复']] as const as [value, label] (value)}
    <button type="button" class="chip" aria-pressed={postFilter === value} onclick={() => (postFilter = value)}>{label}</button>
  {/each}
</div>

{#if postsLoaded && hidesPosts && posts.length > 0}
  <p class="mx-4 mt-3 rounded-lg bg-accent-soft px-3 py-2 text-xs leading-relaxed text-accent-text" data-testid="profile-recovered-notice">
    {isSelf ? '你' : '该用户'}隐藏了主页动态，以下为检索到的公开足迹{#if recoveredCount > 0}（含补全 <b class="font-semibold tabular-nums">{recoveredCount}</b> 条）{/if}
  </p>
{:else if postsLoaded && recoveredCount > 0}
  <p class="mx-4 mt-3 rounded-lg bg-accent-soft px-3 py-2 text-xs leading-relaxed text-accent-text" data-testid="profile-recovered-notice">
    已通过全站公开记录补全 <b class="font-semibold tabular-nums">{recoveredCount}</b> 条发言
  </p>
{/if}

{#if shownPosts.length}
  <ul class="mt-1 divide-y divide-line">
    {#each shownPosts as item, __i (uniqueKey(postKey(item), __i))}
      {const reply = $derived(isReplyPost(item))}
      {const title = $derived(item.title.replace(/^回复\s*[：:]\s*/, '').trim())}
      {const body = $derived(item.content.replace(/\s+/g, ' ').trim())}
      <li class="relative px-4 py-3.5 transition-colors hover:bg-hover">
        <div class="flex items-center gap-2 text-xs text-ink-3">
          {#if item.fname}
            <button
              type="button"
              class="relative z-[1] inline-flex h-6 min-w-0 items-center rounded-full bg-sunken px-2.5 text-ink-2 hover:text-accent-text pointer-coarse:h-9"
              onclick={() => onOpenForum(item)}><span class="truncate">{forumTitle(item.fname)}</span></button
            >
          {/if}
          {#if timeOf(item) > 0}<time class="shrink-0" title={fullTime(item.created_at)}>{timeAgo(item.created_at)}</time>{/if}
          <span class="ml-auto shrink-0">{reply ? '回复' : '主题贴'}</span>
        </div>
        <button type="button" class="mt-1.5 block w-full text-left after:absolute after:inset-0" onclick={() => onOpenSnapshot(item)}>
          {#if reply}
            <span class="line-clamp-3 text-[15px] leading-relaxed text-ink">{body || (item.images.length ? '[图片]' : '（无文字内容）')}</span>
            {#if title}<span class="mt-1.5 block truncate rounded-md bg-sunken px-2.5 py-1.5 text-xs text-ink-3">原贴：{title}</span>{/if}
          {:else}
            <span class="line-clamp-2 text-[15px] leading-relaxed font-medium text-ink">{title || body || '（无标题）'}</span>
            {#if title && body}<span class="mt-1 line-clamp-2 text-sm leading-relaxed text-ink-2">{body}</span>{/if}
          {/if}
        </button>
        {#if item.images.length}
          <div class="relative z-[1] mt-2">
            <ImageGrid compact images={item.images.map((url) => ({ thumb_url: url, origin_url: url, width: null, height: null }))} />
          </div>
        {/if}
      </li>
    {/each}
  </ul>
{:else if postsLoading}
  <div class="divide-y divide-line" aria-busy="true" aria-label="正在加载发帖动态" data-testid="profile-posts-skeleton">
    {#each [0, 1, 2, 3] as i (i)}
      <div class="space-y-2.5 px-4 py-3.5">
        <div class="flex items-center gap-2">
          <span class="skeleton h-4 w-16 rounded-sm"></span>
          <span class="skeleton h-3 w-20 rounded-sm"></span>
        </div>
        <span class="skeleton block h-4 rounded-sm {i % 2 === 0 ? 'w-4/5' : 'w-3/4'}"></span>
        <span class="skeleton block h-3.5 w-full rounded-sm"></span>
      </div>
    {/each}
  </div>
{:else if postsError}
  <State compact title="贴子加载失败" text={postsError} retry={() => onLoadPosts()} />
{:else if hidesPosts && postFilter === 'all'}
  <div class="flex flex-col items-center px-6 py-12 text-center" data-testid="profile-hidden-notice">
    <EyeOff size={28} class="text-ink-3" />
    <p class="mt-3 text-sm font-medium text-ink">{isSelf ? '你' : '对方'}隐藏了主页动态，暂未检索到公开足迹</p>
    <p class="mt-1 max-w-64 text-xs leading-relaxed text-ink-3">暂未在公开贴中检索到近期发言</p>
  </div>
{:else if postsLoaded}
  <State compact text={postFilter === 'all' ? '暂无贴子' : '这一类暂时没有内容'} />
{/if}

{#if posts.length && (postsMore || postsError)}
  <div class="flex flex-col items-center gap-2 py-5">
    {#if postsError}<p class="text-sm text-danger-text" role="alert">{postsError}</p>{/if}
    <button type="button" class="btn" disabled={postsLoading} onclick={() => onLoadPosts(postsMore)}>
      {postsLoading ? '正在加载…' : postsError ? '重试' : '加载更多'}
    </button>
  </div>
{/if}
