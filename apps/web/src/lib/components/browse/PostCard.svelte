<script lang="ts">
  import Ellipsis from 'lucide-svelte/icons/ellipsis';
  import { dedupeBy, uniqueKey } from '$lib/utils/dedupe';
  import MessageSquare from 'lucide-svelte/icons/message-square';
  import ThumbsUp from 'lucide-svelte/icons/thumbs-up';
  import { api, errorText } from '$lib/api';
  import { data } from '$lib/stores/data.svelte';
  import { readingPrefs } from '$lib/stores/prefs.svelte';
  import { swrCache } from '$lib/stores/swr-cache';
  import { ui } from '$lib/stores/ui.svelte';
  import { attachLongPress } from '$lib/utils/long-press';
  import type { AuthorBrief, CommentItem, PostItem, ThreadSummary } from '$lib/types';
  import {
    countText,
    displayName,
    fullTime,
    hasInvisibleNickname,
    isVisuallyBlankName,
    levelTier,
    stripReplyPrefix,
    timeAgo,
  } from '$lib/utils/format';
  import { noteColor } from '$lib/utils/labels';
  import Badge from '../ui/Badge.svelte';
  import { openContextMenu, openMenu, openMenuAt } from '../ui/Menu.svelte';
  import AuthorAvatar from './AuthorAvatar.svelte';
  import { contentMenuHeader, postMenu } from './content-menu';
  import FoldBar from './FoldBar.svelte';
  import ImageGrid from './ImageGrid.svelte';
  import RichText from './RichText.svelte';
  import VideoPlayer from './VideoPlayer.svelte';

  interface Props {
    post: PostItem;
    thread: ThreadSummary;
    target?: boolean;
    targetCid?: number | null;
    agreed?: boolean;
    agreeCount?: number;
    agreeBusy?: boolean;
    refreshCommentsSeq?: number;
    pendingIds?: Record<number, boolean>;
    onremove: () => void;
    onAgree?: (post: PostItem) => void;
    onReplyFloor?: (post: PostItem) => void;
    onReplyComment?: (post: PostItem, comment: CommentItem) => void;
    onDeletedComment?: (pid: number, cid: number) => void;
    onOpenComments?: (post: PostItem) => void;
  }
  let {
    post,
    thread,
    target = false,
    targetCid = null,
    agreed = false,
    agreeCount,
    agreeBusy = false,
    refreshCommentsSeq = 0,
    pendingIds = {},
    onremove,
    onAgree,
    onReplyFloor,
    onReplyComment,
    onDeletedComment,
    onOpenComments,
  }: Props = $props();

  function floorMenuItems() {
    return postMenu(thread, post, onremove, {
      onReply: onReplyFloor ? () => onReplyFloor(post) : undefined,
    });
  }

  function subCommentMenuItems(comment: CommentItem) {
    return postMenu(
      thread,
      comment,
      () => {
        removed = [...removed, comment.cid];
        swrCache.invalidateComments(thread.tid, post.pid);
        onDeletedComment?.(post.pid, comment.cid);
      },
      {
        isThreadAuthor: Boolean(thread.author.portrait) && comment.author.portrait === thread.author.portrait,
        onReply: onReplyComment
          ? () => onReplyComment(post, comment)
          : onOpenComments
            ? () => onOpenComments(post)
            : undefined,
      },
    );
  }

  let expanded = $state(false);
  let extra = $state<CommentItem[] | null>(null);
  let commentPage = $state(0);
  let commentsMore = $state(true);
  let loading = $state(false);
  let removed = $state<number[]>([]);
  let scrolledCid = $state<number | null>(null);
  let failedCid = $state<number | null>(null);
  let lastRefreshSeq = 0;

  const displayAgreeCount = $derived(agreeCount ?? post.agree_num);
  const comments = $derived(dedupeBy((extra ?? post.comments).filter((c) => !removed.includes(c.cid)), (c) => c.cid));
  const remaining = $derived(
    extra ? (commentsMore ? Math.max(0, post.sub_comment_num - extra.length) : 0) : post.sub_comment_num - post.comments.length,
  );
  const totalCommentsCount = $derived(Math.max(post.sub_comment_num, comments.length));

  function prefetchFloorComments() {
    if (!onOpenComments || totalCommentsCount <= 0) return;
    void swrCache.prefetchComments(thread.tid, post.pid);
  }

  function openCommentsDetail(e?: MouseEvent) {
    e?.stopPropagation();
    if (onOpenComments) {
      void swrCache.prefetchComments(thread.tid, post.pid);
      onOpenComments(post);
      return;
    }
    void more();
  }

  const mode = $derived(post.display_mode);
  /** 一楼的配图有时只跟着帖子信息下发 */
  const images = $derived(post.images.length || post.floor !== 1 ? post.images : thread.images);
  const folded = $derived((mode === 'collapsed' || mode === 'hidden') && !expanded && !target);

  $effect(() => {
    if (targetCid == null || targetCid <= 0) {
      scrolledCid = null;
      failedCid = null;
      return;
    }
    const cid = targetCid;
    if (comments.some((c) => c.cid === cid)) {
      expanded = true;
      if (scrolledCid !== cid) {
        scrolledCid = cid;
        requestAnimationFrame(() => {
          document.querySelector(`[data-cid="${cid}"]`)?.scrollIntoView({ block: 'center', behavior: 'smooth' });
        });
      }
      return;
    }
    if (remaining > 0 && !loading && failedCid !== cid) {
      expanded = true;
      void more(cid);
    }
  });

  $effect(() => {
    if (
      readingPrefs.autoExpandShortComments &&
      !extra &&
      !loading &&
      post.sub_comment_num > 0 &&
      post.sub_comment_num <= 3 &&
      remaining > 0
    ) {
      void more();
    }
  });

  $effect(() => {
    if (refreshCommentsSeq <= 0 || refreshCommentsSeq === lastRefreshSeq) return;
    lastRefreshSeq = refreshCommentsSeq;
    void reloadLatestComments();
  });

  let commentSeq = 0;

  async function reloadLatestComments() {
    const mySeq = ++commentSeq;
    const targetTid = post.tid;
    const targetPid = post.pid;
    loading = true;
    try {
      const targetPage = Math.max(1, commentPage);
      const result = await api.comments(targetTid, targetPid, targetPage);
      if (mySeq !== commentSeq || post.tid !== targetTid || post.pid !== targetPid) return;
      const base = extra ?? post.comments;
      const known = new Set(base.map((c) => c.cid));
      extra = [...base, ...result.items.filter((c) => !known.has(c.cid))];
      commentPage = targetPage;
      commentsMore = result.has_more;
    } catch {
      // 静默忽略刷新失败
    } finally {
      if (mySeq === commentSeq) loading = false;
    }
  }

  function shouldIgnoreReplyClick(event: MouseEvent): boolean {
    const selection = window.getSelection()?.toString();
    if (selection && selection.trim().length > 0) return true;
    if (event.target instanceof Element && event.target.closest('a, button, img, video, [data-no-reply]')) {
      return true;
    }
    return false;
  }

  async function more(targetForError?: number) {
    loading = true;
    try {
      const next = commentPage + 1;
      const result = await api.comments(post.tid, post.pid, next);
      const known = new Set((extra ?? []).map((c) => c.cid));
      extra = [...(extra ?? []), ...result.items.filter((c) => !known.has(c.cid))];
      commentPage = next;
      commentsMore = result.has_more;
    } catch (e) {
      if (targetForError != null) failedCid = targetForError;
      ui.toast(errorText(e), 'danger');
    } finally {
      loading = false;
    }
  }
  const classic = $derived(readingPrefs.postLayout === 'classic');
  const metaParts = $derived.by(() => {
    const parts: string[] = [];
    if (post.floor > 0) parts.push(`第${post.floor}楼`);
    const date = timeAgo(post.create_time);
    if (date) parts.push(date);
    if (post.author?.ip_location && !readingPrefs.hideIpLocation) parts.push(post.author.ip_location);
    return parts;
  });
  function openAuthor(author?: AuthorBrief | null) {
    if (!author?.portrait) return;
    data.seedUser({
      portrait: author.portrait,
      nick_name: author.nick_name,
      user_name: author.user_name,
      avatar_url: author.avatar_url,
      level: author.level,
      ip_location: author.ip_location,
      is_bawu: author.is_bawu,
      local_note: author.local_note,
    });
    ui.openProfile(author.portrait);
  }
</script>

{#snippet authorMeta(author: AuthorBrief | null | undefined, op: boolean)}
  {const note = $derived(data.noteOf(author))}
  {const remarks = $derived(note ? [note.alias, ...note.tags].filter(Boolean) : [])}
  <button
    class="relative z-10 min-w-0 truncate rounded text-left font-medium text-ink hover:text-accent-text pointer-coarse:-my-2 pointer-coarse:py-2"
    onclick={() => openAuthor(author)}>{displayName(author)}</button
  >
  {#if hasInvisibleNickname(author)}
    <span class="inline-flex h-4 shrink-0 items-center rounded-full bg-warn-soft px-1.5 text-[10px] leading-none font-medium whitespace-nowrap text-warn-text">隐形昵称</span>
  {/if}
  {#if (author?.level ?? 0) > 0}
    <span class="lv-diamond {levelTier(author!.level)}" title="本吧 Lv.{author!.level}"><span>{author!.level}</span></span>
  {/if}
  {#if op}<Badge tone="info">楼主</Badge>{/if}
  {#if author?.is_bawu}<Badge tone="success">吧务</Badge>{/if}
  {#if note && remarks.length}
    <button
      class="relative z-10 inline-flex h-5 max-w-40 min-w-0 items-center rounded-md px-1.5 text-xs"
      style:--c={noteColor(note.color)}
      style:background="color-mix(in srgb, var(--c) 13%, transparent)"
      style:color="color-mix(in srgb, var(--c) 68%, var(--ink))"
      title={note.memo || '你的备注'}
      onclick={() => openAuthor(author)}><span class="truncate">{remarks.join(' · ')}</span></button
    >
  {/if}
  {#if note?.is_whitelisted}<Badge tone="success">白名单</Badge>{/if}
{/snippet}

{#if folded}
  <FoldBar note={post.floor > 0 ? `${post.floor} 楼` : '回复'} badges={post.badges} onexpand={() => (expanded = true)} />
{:else}
  <!-- 右键只是快捷方式，同样的操作在「…」里都有 -->
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <article
    data-pid={post.pid}
    data-layout={classic ? 'classic' : 'stream'}
    class="flex scroll-mt-16 border-b border-line/80 {classic
      ? 'flex-col md:flex-row'
      : 'gap-2 px-4 py-[var(--read-floor-py,8px)] max-md:px-3'} {mode === 'highlighted' || target ? 'bg-accent-soft' : ''} {mode === 'dimmed'
      ? 'opacity-50 transition-opacity focus-within:opacity-100 hover:opacity-100'
      : ''}"
    oncontextmenu={(e) => openContextMenu(e, floorMenuItems(), { header: contentMenuHeader(post) })}
    {@attach attachLongPress({
      ignoreClosest: '[data-cid]',
      onTrigger: ({ x, y }) => openMenuAt(x, y, floorMenuItems(), { header: contentMenuHeader(post) }),
    })}
  >
    {#if classic}
      <!-- 经典双栏：宽屏左侧固定 144px 作者栏，窄屏自动回退为单栏顶部 -->
      <div class="flex items-center gap-2 border-line/70 px-3.5 pt-2 pb-1 md:w-[144px] md:shrink-0 md:flex-col md:items-center md:gap-1.5 md:border-r md:bg-sunken/35 md:px-2.5 md:py-3 md:text-center">
        <span class="md:hidden"><AuthorAvatar author={post.author} size={30} /></span>
        <span class="hidden md:inline-flex"><AuthorAvatar author={post.author} size={46} /></span>
        <div class="flex min-w-0 flex-1 flex-wrap items-center gap-x-1.5 gap-y-0.5 text-[12.5px] md:w-full md:flex-none md:flex-col md:items-center">
          {@render authorMeta(post.author, post.is_thread_author)}
        </div>
        <div class="flex shrink-0 items-center gap-1 md:hidden">
          <button
            type="button"
            data-testid="post-agree-btn"
            class="inline-flex h-7 items-center gap-1 rounded-md px-1.5 text-xs tabular-nums transition-colors hover:bg-press max-md:min-h-9 max-md:px-2 pointer-coarse:min-h-9 pointer-coarse:px-2 {agreed
              ? 'font-medium text-accent-text'
              : 'text-ink-3 hover:text-ink'}"
            aria-pressed={agreed}
            aria-busy={agreeBusy}
            aria-label={agreed ? '取消点赞' : '点赞'}
            onclick={(e) => {
              e.stopPropagation();
              onAgree?.(post);
            }}
          >
            <ThumbsUp size={13} class={agreed ? 'fill-current' : ''} />{#if displayAgreeCount > 0}{countText(displayAgreeCount)}{/if}
          </button>
          <button
            class="flex size-7 items-center justify-center rounded-md text-ink-3 hover:bg-press hover:text-ink max-md:size-9 pointer-coarse:size-9"
            aria-label={post.floor > 0 ? `${post.floor} 楼更多操作` : '该回复更多操作'}
            onclick={(e) => openMenu(e, postMenu(thread, post, onremove))}><Ellipsis size={15} /></button
          >
        </div>
      </div>
    {:else}
      <AuthorAvatar author={post.author} size={30} />
    {/if}
    <div class="min-w-0 flex-1 {classic ? 'px-4 pt-1 pb-2 max-md:px-3 md:py-3' : ''}">
      <div class="flex min-h-4 items-center gap-2 text-[12.5px] text-ink-2 {classic && !post.badges.length ? 'max-md:hidden md:hidden' : ''}">
        <div class="flex min-w-0 flex-1 flex-wrap items-center gap-x-1.5 gap-y-0.5">
          {#if !classic}
            {@render authorMeta(post.author, post.is_thread_author)}
          {/if}
          {#each post.badges as badge, i (i)}<Badge tone={badge.tone}>{badge.label}</Badge>{/each}
        </div>
        {#if !classic || post.badges.length}
          <div class="flex shrink-0 items-center gap-1 {classic ? 'max-md:hidden' : ''}">
            <button
              type="button"
              data-testid="post-agree-btn"
              class="inline-flex h-6 items-center gap-1 rounded-md px-1.5 text-xs tabular-nums transition-colors hover:bg-press max-md:min-h-9 max-md:px-2 pointer-coarse:min-h-9 pointer-coarse:px-2 {agreed
                ? 'font-medium text-accent-text'
                : 'text-ink-3 hover:text-ink'}"
              aria-pressed={agreed}
              aria-busy={agreeBusy}
              aria-label={agreed ? '取消点赞' : '点赞'}
              onclick={(e) => {
                e.stopPropagation();
                onAgree?.(post);
              }}
            >
              <ThumbsUp size={12} class={agreed ? 'fill-current' : ''} />{#if displayAgreeCount > 0}{countText(displayAgreeCount)}{/if}
            </button>
            <button
              class="flex size-6 items-center justify-center rounded-md text-ink-3 hover:bg-press hover:text-ink max-md:size-9 pointer-coarse:size-9"
              aria-label={post.floor > 0 ? `${post.floor} 楼更多操作` : '该回复更多操作'}
              onclick={(e) => openMenu(e, floorMenuItems(), { header: contentMenuHeader(post) })}><Ellipsis size={14} /></button
            >
          </div>
        {/if}
      </div>
      <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
      <div
        class="read text-read {classic && !post.badges.length ? 'mt-0.5 md:mt-0' : 'mt-0.5'} {onReplyFloor
          ? 'cursor-pointer rounded transition-colors hover:bg-hover/35'
          : ''}"
        onclick={(e) => {
          if (!onReplyFloor || shouldIgnoreReplyClick(e)) return;
          onReplyFloor(post);
        }}
      >
        <RichText text={post.content} />
      </div>
      {#if images.length}<ImageGrid {images} />{/if}
      {#if post.videos?.length}
        <div class="mt-2 space-y-2" data-no-reply>
          {#each post.videos as v, __i (uniqueKey(v.url, __i))}
            <VideoPlayer
              url={v.url}
              coverUrl={v.cover_url}
              duration={v.duration}
              width={v.width}
              height={v.height}
            />
          {/each}
        </div>
      {/if}

      <div class="mt-0.5 flex items-center justify-between gap-2 text-[11px] text-ink-3 tabular-nums">
        <div class="flex min-w-0 items-center gap-2">
          <span class="truncate" title={fullTime(post.create_time)}>
            {#if pendingIds[post.pid]}发送中…{:else}{metaParts.join(' · ')}{/if}
          </span>
          {#if onReplyFloor}
            <button
              type="button"
              data-testid="post-reply-btn"
              class="inline-flex shrink-0 items-center gap-1 rounded px-1.5 py-0.5 text-[11px] text-ink-3 transition-colors hover:bg-hover hover:text-ink max-md:min-h-9 pointer-coarse:min-h-9"
              onclick={(e) => {
                e.stopPropagation();
                onReplyFloor(post);
              }}
            >
              <MessageSquare size={11} />回复
            </button>
          {/if}
        </div>
        {#if classic && !post.badges.length}
          <div class="hidden shrink-0 items-center gap-1.5 md:flex">
            <button
              type="button"
              data-testid="post-agree-btn"
              class="inline-flex h-6 items-center gap-1 rounded-md px-1.5 text-xs tabular-nums transition-colors hover:bg-press max-md:min-h-9 max-md:px-2 pointer-coarse:min-h-9 pointer-coarse:px-2 {agreed
                ? 'font-medium text-accent-text'
                : 'text-ink-3 hover:text-ink'}"
              aria-pressed={agreed}
              aria-busy={agreeBusy}
              aria-label={agreed ? '取消点赞' : '点赞'}
              onclick={(e) => {
                e.stopPropagation();
                onAgree?.(post);
              }}
            >
              <ThumbsUp size={12} class={agreed ? 'fill-current' : ''} />{#if displayAgreeCount > 0}{countText(displayAgreeCount)}{/if}
            </button>
            <button
              class="flex size-6 items-center justify-center rounded-md hover:bg-press hover:text-ink max-md:size-9 pointer-coarse:size-9"
              aria-label={post.floor > 0 ? `${post.floor} 楼更多操作` : '该回复更多操作'}
              onclick={(e) => openMenu(e, floorMenuItems(), { header: contentMenuHeader(post) })}><Ellipsis size={14} /></button
            >
          </div>
        {/if}
      </div>

      {#if comments.length || remaining > 0}
        <!-- svelte-ignore a11y_no_static_element_interactions -->
        <div
          class="mt-1.5 space-y-0.5 rounded-lg bg-sunken/75 px-2.5 py-1.5"
          onpointerdown={prefetchFloorComments}
          onmouseenter={prefetchFloorComments}
        >
          {#each comments as comment, __i (uniqueKey(comment.cid, __i))}
            <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
            <div
              data-cid={comment.cid}
              class="group flex items-start gap-1 rounded px-0.5 py-0.5 transition-colors {onReplyComment || onOpenComments
                ? 'cursor-pointer hover:bg-hover/60'
                : ''} {targetCid === comment.cid ? 'bg-accent-soft ring-1 ring-accent/30' : ''}"
              onclick={(e) => {
                if (shouldIgnoreReplyClick(e)) return;
                if (onOpenComments) {
                  openCommentsDetail(e);
                } else if (onReplyComment) {
                  onReplyComment(post, comment);
                }
              }}
              oncontextmenu={(e) => {
                e.stopPropagation();
                openContextMenu(e, subCommentMenuItems(comment), { header: contentMenuHeader(comment) });
              }}
              {@attach attachLongPress({
                onTrigger: ({ x, y }) => openMenuAt(x, y, subCommentMenuItems(comment), { header: contentMenuHeader(comment) }),
              })}
            >
              <div class="min-w-0 flex-1 text-[length:var(--read-sub-size,12px)] leading-[1.45]">
                <span class="inline-flex flex-wrap items-center gap-1 align-baseline font-medium text-ink-2">
                  <button
                    class="relative z-10 min-w-0 truncate rounded text-left font-medium text-ink-2 hover:text-accent-text"
                    onclick={() => openAuthor(comment.author)}>{displayName(comment.author)}</button
                  >
                  {#if hasInvisibleNickname(comment.author)}
                    <span class="inline-flex h-4 shrink-0 items-center rounded-full bg-warn-soft px-1.5 text-[10px] leading-none font-medium whitespace-nowrap text-warn-text">隐形昵称</span>
                  {/if}
                  {#if comment.author.portrait === thread.author.portrait}<Badge tone="info">楼主</Badge>{/if}
                  {#if comment.author.is_bawu}<Badge tone="success">吧务</Badge>{/if}
                  {#each comment.badges as badge, i (i)}<Badge tone={badge.tone}>{badge.label}</Badge>{/each}
                </span>{#if comment.reply_to_name}{const to = $derived(comment.reply_to_portrait)}{const replyToLabel = $derived(isVisuallyBlankName(comment.reply_to_name) ? '隐形昵称' : comment.reply_to_name)}<span class="text-ink-3">&nbsp;回复&nbsp;</span><button
                    class="inline font-medium text-ink-2 hover:text-accent-text disabled:cursor-default disabled:hover:text-ink-2"
                    data-inline-link
                    disabled={!to}
                    onclick={() => {
                      if (!to) return;
                      data.seedUser({ portrait: to, nick_name: comment.reply_to_name ?? undefined });
                      ui.openProfile(to);
                    }}>{replyToLabel}</button
                  ><span class="text-ink-3">：</span>{:else}<span class="text-ink-3">：</span>{/if}<span class="read text-ink"><RichText text={stripReplyPrefix(comment.content, comment.reply_to_name)} /></span>{#if pendingIds[comment.cid]}<span class="ml-1.5 text-[11px] text-ink-3">发送中…</span>{/if}
              </div>
              <button
                class="-my-1 -mr-1 flex min-h-8 min-w-8 shrink-0 items-center justify-center rounded-md text-ink-3 opacity-0 group-hover:opacity-100 hover:bg-press hover:text-ink focus-visible:opacity-100 touch:opacity-100 max-md:size-9 md:my-0 md:mr-0 md:size-5 md:min-h-0 md:min-w-0 pointer-coarse:min-h-9 pointer-coarse:min-w-9"
                aria-label="对 {displayName(comment.author)} 的回复进行更多操作"
                onclick={(e) => {
                  e.stopPropagation();
                  openMenu(e, subCommentMenuItems(comment), { header: contentMenuHeader(comment) });
                }}><Ellipsis size={13} /></button
              >
            </div>
          {/each}
          {#if remaining > 0}
            <button
              type="button"
              data-testid="post-open-comments"
              class="link inline-flex min-h-5 items-center px-0.5 pt-0.5 text-[12px] disabled:text-ink-3 max-md:min-h-9 pointer-coarse:min-h-9"
              disabled={!onOpenComments && loading}
              onpointerdown={prefetchFloorComments}
              onclick={openCommentsDetail}
              >{!onOpenComments && loading
                ? '正在加载…'
                : onOpenComments
                  ? `查看全部 ${totalCommentsCount} 条回复 ›`
                  : `查看${extra || comments.length ? '其余' : ''} ${remaining} 条回复`}</button
            >
          {:else if onOpenComments && totalCommentsCount > 0}
            <button
              type="button"
              data-testid="post-open-comments"
              class="link inline-flex min-h-5 items-center px-0.5 pt-0.5 text-[12px] max-md:min-h-9 pointer-coarse:min-h-9"
              onpointerdown={prefetchFloorComments}
              onclick={openCommentsDetail}>查看 {totalCommentsCount} 条楼中楼详情 ›</button
            >
          {/if}
        </div>
      {/if}
    </div>
  </article>
{/if}
