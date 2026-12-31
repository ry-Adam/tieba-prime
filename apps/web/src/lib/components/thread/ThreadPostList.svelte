<script lang="ts">
  import Pager from '$lib/components/browse/Pager.svelte';
  import PostCard from '$lib/components/browse/PostCard.svelte';
  import State from '$lib/components/ui/State.svelte';
  import type { CommentItem, PostItem, ThreadDetail, ThreadSummary } from '$lib/types';
  import { uniqueKey } from '$lib/utils/dedupe';

  interface Props {
    detail: ThreadDetail | null;
    thread: ThreadSummary | undefined;
    posts: PostItem[];
    page: number;
    loading: boolean;
    error: string | null;
    staleView: boolean;
    searchQuery: string;
    lzOnly: boolean;
    targetPid: number | null;
    targetCid: number | null;
    agreedMap: Record<string, boolean>;
    agreeBusyMap: Record<string, boolean>;
    commentRefreshSeq: Record<number, number>;
    pendingReplyIds: Record<number, boolean>;
    agreeCountOf: (key: string, base: number) => number;
    onLoadPage: (p: number) => void;
    onCloseTab: () => void;
    onRemovePost: (pid: number) => void;
    onToggleAgree: (post: PostItem) => void;
    onReplyFloor: (post: PostItem) => void;
    onReplyComment: (post: PostItem, comment: CommentItem) => void;
    onDeletedComment?: (pid: number, cid: number) => void;
    onOpenComments: (post: PostItem) => void;
  }

  let {
    detail,
    thread,
    posts,
    page,
    loading,
    error,
    staleView,
    searchQuery,
    lzOnly,
    targetPid,
    targetCid,
    agreedMap,
    agreeBusyMap,
    commentRefreshSeq,
    pendingReplyIds,
    agreeCountOf,
    onLoadPage,
    onCloseTab,
    onRemovePost,
    onToggleAgree,
    onReplyFloor,
    onReplyComment,
    onDeletedComment,
    onOpenComments,
  }: Props = $props();
</script>

{#if !detail || !thread}
  {#if error && !loading}
    <State title="帖子加载失败" text={error} retry={() => onLoadPage(page)} />
  {:else}
    <div class="divide-y divide-line" aria-busy="true" aria-label="正在加载楼层">
      {#each [0, 1, 2] as row (row)}
        <div class="flex gap-2.5 px-5 py-3.5 max-md:px-3.5">
          <span class="size-[34px] shrink-0 animate-pulse rounded-full bg-sunken"></span>
          <div class="min-w-0 flex-1 space-y-2">
            <div class="flex items-center gap-2">
              <span class="h-3.5 w-24 animate-pulse rounded bg-sunken"></span>
              <span class="h-3 w-12 animate-pulse rounded bg-sunken"></span>
            </div>
            <span class="block h-3.5 w-11/12 animate-pulse rounded bg-sunken"></span>
            <span class="block h-3.5 animate-pulse rounded bg-sunken {row === 1 ? 'w-3/4' : 'w-2/3'}"></span>
          </div>
        </div>
      {/each}
    </div>
  {/if}
{:else}
  {#if error}<State compact text={error} retry={() => onLoadPage(page)} />{/if}
  <div class="transition-opacity {staleView ? 'opacity-60' : ''}">
    {#each posts as post, __i (uniqueKey(post.pid, __i))}
      <div data-pid={post.pid} data-floor={post.floor}>
        <PostCard
          {post}
          {thread}
          target={post.pid === targetPid}
          targetCid={post.pid === targetPid ? targetCid : null}
          agreed={Boolean(agreedMap[String(post.pid)])}
          agreeCount={agreeCountOf(String(post.pid), post.agree_num)}
          agreeBusy={Boolean(agreeBusyMap[String(post.pid)])}
          refreshCommentsSeq={commentRefreshSeq[post.pid] ?? 0}
          pendingIds={pendingReplyIds}
          onremove={() => (post.floor === 1 ? onCloseTab() : onRemovePost(post.pid))}
          onAgree={onToggleAgree}
          onReplyFloor={onReplyFloor}
          onReplyComment={onReplyComment}
          onDeletedComment={onDeletedComment}
          onOpenComments={onOpenComments}
        />
      </div>
    {:else}
      <State compact text={searchQuery.trim() ? '本页没有匹配内容' : lzOnly ? '这一页没有楼主的发言' : page > 1 ? '这一页没有内容' : '暂无回复，抢个沙发吧'} />
    {/each}
  </div>

  <Pager {page} total={detail.total_pages} more={detail.has_more} disabled={loading} onpage={onLoadPage} />
{/if}
