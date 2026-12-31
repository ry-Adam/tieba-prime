<script lang="ts">
  import RichText from '$lib/components/browse/RichText.svelte';
  import Avatar from '$lib/components/ui/Avatar.svelte';
  import type { TiebaMessageItem } from '$lib/types';
  import { uniqueKey } from '$lib/utils/dedupe';
  import { forumTitle, timeAgo } from '$lib/utils/format';

  interface Props {
    kind: 'replies' | 'mentions';
    items: TiebaMessageItem[];
    hasMore: boolean;
    loadingMore: boolean;
    onOpenProfile: (portrait: string, name: string, avatar?: string) => void;
    onOpenMessage: (item: TiebaMessageItem) => void;
    onOpenForum: (fid: number, fname: string) => void;
    onLoadMore: () => void;
  }

  let {
    kind,
    items,
    hasMore,
    loadingMore,
    onOpenProfile,
    onOpenMessage,
    onOpenForum,
    onLoadMore,
  }: Props = $props();
</script>

{#snippet forumPill(fid: number, fname: string)}
  <button
    type="button"
    class="inline-flex max-w-full items-center rounded-full bg-sunken px-2 py-0.5 text-[11px] font-medium text-ink-2 transition-colors hover:bg-hover hover:text-ink max-md:min-h-9 pointer-coarse:min-h-9"
    onclick={() => onOpenForum(fid, fname)}
  >
    <span class="truncate">{forumTitle(fname)}</span>
  </button>
{/snippet}

{#snippet deletedBadge(label: string, title: string, testId: string)}
  <span
    class="inline-flex shrink-0 items-center rounded-full border border-danger/30 bg-danger-soft/75 px-1.5 py-0.5 text-[10px] leading-none font-medium text-danger-text"
    {title}
    data-testid={testId}
  >
    {label}
  </span>
{/snippet}

<div class="divide-y divide-line">
  {#each items as item, i (uniqueKey(item.id || `${item.thread_id}-${item.post_id}-${item.cid}-${item.created_at}`, i))}
    <article class="px-4 py-3.5 transition-colors hover:bg-hover/40" data-testid="msg-item">
      <div class="flex items-start gap-3">
        <button
          type="button"
          class="shrink-0 rounded-full focus-visible:outline focus-visible:outline-accent"
          onclick={() => onOpenProfile(item.author_portrait, item.author_name, item.author_avatar)}
          aria-label="查看 {item.author_name} 的主页"
        >
          <Avatar src={item.author_avatar} name={item.author_name || '贴吧用户'} seed={item.author_portrait || item.author_name} size={38} />
        </button>
        <div class="min-w-0 flex-1">
          <div class="flex flex-wrap items-center gap-x-2 gap-y-0.5">
            <button
              type="button"
              class="truncate text-[13.5px] font-semibold text-ink hover:text-accent-text"
              onclick={() => onOpenProfile(item.author_portrait, item.author_name, item.author_avatar)}
            >
              {item.author_name || '贴吧用户'}
            </button>
            <span class="text-[12px] text-ink-3">
              {#if item.is_floor}回复了你{:else if kind === 'mentions'}@了你{:else}回复了你{/if}
            </span>
            {#if item.preserved_deleted}
              {@render deletedBadge('原回复已删', '这条回复已在贴吧删除，以下为本地保留的原文', 'msg-preserved-reply-badge')}
            {/if}
            {#if item.created_at > 0}
              <span class="ml-auto shrink-0 text-[11px] text-ink-3 tabular-nums">{timeAgo(item.created_at)}</span>
            {/if}
          </div>

          <button type="button" class="mt-1.5 block w-full text-left" onclick={() => onOpenMessage(item)}>
            {#if item.content}
              <div class="text-[14px] leading-relaxed break-words text-ink">
                <RichText text={item.content} />
              </div>
            {:else if !item.title}
              <div class="text-[14px] text-ink-3">点击查看详情</div>
            {/if}
            {#if item.quote_content}
              <div class="mt-2 rounded-lg border border-line/70 bg-sunken/70 px-2.5 py-1.5 text-[12px] leading-relaxed text-ink-2">
                <div class="line-clamp-2 break-words">
                  {item.quote_author ? `${item.quote_author}：` : ''}<RichText text={item.quote_content} />
                </div>
              </div>
            {/if}
            {#if item.title}
              <div class="mt-2 flex flex-wrap items-center gap-1.5">
                <span class="min-w-0 flex-1 truncate rounded-lg bg-sunken/50 px-2.5 py-1 text-[12px] text-ink-2">
                  {item.title}
                </span>
                {#if item.preserved_thread_deleted}
                  {@render deletedBadge('原帖已删', '原帖已删除，已由本地留存保留原标题', 'msg-preserved-thread-badge')}
                {/if}
              </div>
            {:else if item.preserved_thread_deleted}
              <div class="mt-2">
                {@render deletedBadge('原帖已删', '原帖已删除，已由本地留存保留原标题', 'msg-preserved-thread-badge')}
              </div>
            {/if}
          </button>

          <div class="mt-2 flex flex-wrap items-center justify-between gap-2">
            {#if item.forum_name}
              {@render forumPill(item.forum_id, item.forum_name)}
            {:else}
              <span></span>
            {/if}
            <button
              type="button"
              class="inline-flex items-center text-[12px] text-accent-text hover:underline max-md:min-h-9 pointer-coarse:min-h-9"
              onclick={() => onOpenMessage(item)}
            >
              查看原帖
            </button>
          </div>
        </div>
      </div>
    </article>
  {/each}
</div>

{#if hasMore}
  <div class="flex justify-center py-4">
    <button type="button" class="btn h-8 px-4 text-xs max-md:min-h-9 pointer-coarse:min-h-9" disabled={loadingMore} onclick={onLoadMore}>
      {loadingMore ? '加载中…' : '加载更多'}
    </button>
  </div>
{/if}
