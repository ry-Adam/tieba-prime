<script lang="ts">
  import MessageSquare from 'lucide-svelte/icons/message-square';
  import RichText from '$lib/components/browse/RichText.svelte';
  import Avatar from '$lib/components/ui/Avatar.svelte';
  import State from '$lib/components/ui/State.svelte';
  import { uniqueKey } from '$lib/utils/dedupe';
  import { countText, forumTitle, timeAgo } from '$lib/utils/format';
  import type { PostSort, SearchPostRow } from './search-helpers';

  interface Props {
    items: SearchPostRow[];
    compact?: boolean;
    postSort?: PostSort;
    onlyThread?: boolean;
    scope?: { fid?: number; fname: string } | null;
    loading?: boolean;
    loadingMore?: boolean;
    loaded?: boolean;
    hasMore?: boolean;
    error?: string | null;
    onOpenPost: (item: SearchPostRow) => void;
    onSwitchPostSort?: (next: PostSort) => void;
    onSwitchOnlyThread?: (next: boolean) => void;
    onClearScope?: () => void;
    onRetry?: () => void;
    onLoadMore?: () => void;
  }

  let {
    items,
    compact = false,
    postSort = 'time',
    onlyThread = true,
    scope = null,
    loading = false,
    loadingMore = false,
    loaded = false,
    hasMore = false,
    error = null,
    onOpenPost,
    onSwitchPostSort,
    onSwitchOnlyThread,
    onClearScope,
    onRetry,
    onLoadMore,
  }: Props = $props();
</script>

{#snippet postList(rows: SearchPostRow[])}
  <ul class="divide-y divide-line overflow-hidden rounded-xl border border-line bg-panel max-md:rounded-none max-md:border-x-0">
    {#each rows as item, __i (uniqueKey(item.key, __i))}
      <li>
        <button
          type="button"
          class="block w-full px-4 py-3.5 text-left transition-colors hover:bg-hover"
          onclick={() => onOpenPost(item)}
        >
          <div class="flex items-start justify-between gap-3">
            <h3 class="min-w-0 text-[15px] leading-snug font-medium text-ink">
              <RichText text={item.title || '无标题帖子'} linkify={false} />
            </h3>
            {#if item.fname}
              <span class="shrink-0 rounded-full bg-sunken px-2 py-0.5 text-[11px] whitespace-nowrap text-ink-2">
                {forumTitle(item.fname)}
              </span>
            {/if}
          </div>
          {#if item.content}
            <p class="mt-1.5 line-clamp-2 text-[13px] leading-relaxed text-ink-2">
              <RichText text={item.content} linkify={false} />
            </p>
          {/if}
          <div class="mt-2 flex items-center gap-2 text-xs text-ink-3">
            <Avatar src="" name={item.author_name || '贴吧用户'} size={18} />
            <span class="truncate">{item.author_name || '贴吧用户'}</span>
            {#if item.create_time > 0}
              <span>·</span>
              <span class="tabular-nums">{timeAgo(item.create_time)}</span>
            {/if}
            {#if item.reply_num !== null}
              <span class="ml-auto inline-flex items-center gap-1 tabular-nums">
                <MessageSquare size={11} />
                <span>{countText(item.reply_num)}</span>
              </span>
            {:else if item.is_reply}
              <span class="ml-auto inline-flex items-center gap-1 rounded-sm bg-sunken px-1.5 py-0.5 text-[10px]">
                <MessageSquare size={10} />回复
              </span>
            {/if}
          </div>
        </button>
      </li>
    {/each}
  </ul>
{/snippet}

{#if compact}
  {@render postList(items.slice(0, 5))}
{:else}
  <div class="mt-3">
    <!-- 顶部清爽双筛选条 -->
    <div class="mb-3 flex flex-wrap items-center justify-between gap-2 pb-1 text-xs">
      <div class="flex flex-wrap items-center gap-1.5">
        <div class="inline-flex rounded-full bg-sunken/80 p-0.5" role="radiogroup" aria-label="排序方式">
          <button
            type="button"
            role="radio"
            class="rounded-full px-2.5 py-1 text-xs transition-colors max-md:min-h-9 pointer-coarse:min-h-9 {postSort === 'time'
              ? 'bg-panel font-medium text-accent-text shadow-xs'
              : 'text-ink-2 hover:text-ink'}"
            aria-checked={postSort === 'time'}
            onclick={() => onSwitchPostSort?.('time')}
          >
            新贴在前
          </button>
          <button
            type="button"
            role="radio"
            class="rounded-full px-2.5 py-1 text-xs transition-colors max-md:min-h-9 pointer-coarse:min-h-9 {postSort === 'relevance'
              ? 'bg-panel font-medium text-accent-text shadow-xs'
              : 'text-ink-2 hover:text-ink'}"
            aria-checked={postSort === 'relevance'}
            onclick={() => onSwitchPostSort?.('relevance')}
          >
            按相关性
          </button>
        </div>
        <div class="inline-flex rounded-full bg-sunken/80 p-0.5" role="radiogroup" aria-label="帖子范围">
          <button
            type="button"
            role="radio"
            class="rounded-full px-2.5 py-1 text-xs transition-colors max-md:min-h-9 pointer-coarse:min-h-9 {onlyThread
              ? 'bg-panel font-medium text-accent-text shadow-xs'
              : 'text-ink-2 hover:text-ink'}"
            aria-checked={onlyThread}
            onclick={() => onSwitchOnlyThread?.(true)}
          >
            仅主题贴
          </button>
          <button
            type="button"
            role="radio"
            class="rounded-full px-2.5 py-1 text-xs transition-colors max-md:min-h-9 pointer-coarse:min-h-9 {!onlyThread
              ? 'bg-panel font-medium text-accent-text shadow-xs'
              : 'text-ink-2 hover:text-ink'}"
            aria-checked={!onlyThread}
            onclick={() => onSwitchOnlyThread?.(false)}
          >
            含全部回复
          </button>
        </div>
      </div>
      {#if loaded && !loading}
        <span class="text-ink-3 tabular-nums">
          {scope ? `${forumTitle(scope.fname)}内` : '全站'}找到 {countText(items.length)}{hasMore ? '+' : ''} 条
        </span>
      {/if}
    </div>

    {#if loading && items.length === 0}
      <div
        class="divide-y divide-line overflow-hidden rounded-xl border border-line bg-panel max-md:rounded-none max-md:border-x-0"
        aria-busy="true"
        aria-label="正在搜索帖子"
        data-testid="search-posts-skeleton"
      >
        {#each { length: 5 } as _, i (i)}
          <div class="space-y-2 px-4 py-3.5">
            <div class="flex items-center gap-2">
              <span class="block h-4 animate-pulse rounded-sm bg-sunken {i % 2 === 0 ? 'w-3/5' : 'w-2/3'}"></span>
              <span class="ml-auto block h-5 w-14 shrink-0 animate-pulse rounded-full bg-sunken/75"></span>
            </div>
            <span class="block h-3.5 w-full animate-pulse rounded-sm bg-sunken/75"></span>
            <span class="block h-3.5 w-4/5 animate-pulse rounded-sm bg-sunken/65"></span>
            <div class="flex items-center gap-2 pt-0.5">
              <span class="block h-3 w-16 animate-pulse rounded-sm bg-sunken/70"></span>
              <span class="block h-3 w-10 animate-pulse rounded-sm bg-sunken/65"></span>
              <span class="ml-auto block h-3 w-10 animate-pulse rounded-sm bg-sunken/65"></span>
            </div>
          </div>
        {/each}
      </div>
    {:else if error && items.length === 0}
      <State title="帖子搜索失败" text={error} retry={onRetry} />
    {:else if items.length === 0}
      <State icon={MessageSquare} title="暂无相关帖子">
        {#if scope && onClearScope}
          <button type="button" class="btn" onclick={onClearScope}>切回全站搜索</button>
        {/if}
        {#if onlyThread && onSwitchOnlyThread}
          <button type="button" class="btn" onclick={() => onSwitchOnlyThread(false)}>
            包含全部回复
          </button>
        {/if}
      </State>
    {:else}
      {@render postList(items)}

      {#if hasMore && onLoadMore}
        <div class="mt-4 flex justify-center">
          <button type="button" class="btn" disabled={loadingMore} onclick={onLoadMore}>
            {loadingMore ? '正在加载…' : '加载更多'}
          </button>
        </div>
      {/if}
    {/if}
  </div>
{/if}
