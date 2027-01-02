<script lang="ts">
  import LoaderCircle from 'lucide-svelte/icons/loader-circle';
  import { dedupeBy, uniqueKey } from '$lib/utils/dedupe';
  import MessageSquare from 'lucide-svelte/icons/message-square';
  import MoreHorizontal from 'lucide-svelte/icons/more-horizontal';
  import Smile from 'lucide-svelte/icons/smile';
  import ThumbsUp from 'lucide-svelte/icons/thumbs-up';
  import X from 'lucide-svelte/icons/x';
  import { api } from '$lib/api';
  import { formatActionError } from '$lib/utils/error';
  import { data } from '$lib/stores/data.svelte';
  import { readingPrefs } from '$lib/stores/prefs.svelte';
  import { swrCache } from '$lib/stores/swr-cache';
  import { lockScrollBleed } from '$lib/utils/keyboard';
  import { attachLongPress } from '$lib/utils/long-press';
  import { ui } from '$lib/stores/ui.svelte';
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
  import Avatar from '../ui/Avatar.svelte';
  import Badge from '../ui/Badge.svelte';
  import { openContextMenu, openMenu, openMenuAt } from '../ui/Menu.svelte';
  import Picture from '../ui/Picture.svelte';
  import AuthorAvatar from './AuthorAvatar.svelte';
  import { contentMenuHeader, postMenu } from './content-menu';
  import RichText from './RichText.svelte';
  import VideoPlayer from './VideoPlayer.svelte';

  let {
    open,
    tid,
    fid,
    thread = null,
    post,
    targetCid = null,
    isOp = false,
    opPortrait = '',
    accountId = undefined,
    agreedFloor = false,
    floorAgreeCount = 0,
    refreshTick = 0,
    pendingIds = {},
    onclose,
    onAgreeFloor,
    onReplyFloor,
    onReplyComment,
    onDeletedComment,
    onDeletedFloor,
    onOpenImages,
  }: {
    open: boolean;
    tid: number;
    fid: number;
    thread?: ThreadSummary | null;
    post: PostItem | null;
    targetCid?: number | null;
    isOp?: boolean;
    /** 楼主头像标识，用于在楼中楼回复里挂「楼主」标 */
    opPortrait?: string;
    accountId?: string;
    agreedFloor?: boolean;
    floorAgreeCount?: number;
    refreshTick?: number;
    pendingIds?: Record<number, boolean>;
    onclose: () => void;
    onAgreeFloor?: (post: PostItem) => void;
    onReplyFloor?: (post: PostItem) => void;
    onReplyComment?: (post: PostItem, comment: CommentItem) => void;
    onDeletedComment?: (cid: number) => void;
    onDeletedFloor?: (pid: number) => void;
    onOpenImages?: (urls: string[], index: number) => void;
  } = $props();

  const id = $props.id();
  let dialog = $state<HTMLDialogElement>();
  let scroller = $state<HTMLElement>();

  let items = $state<CommentItem[]>([]);
  let hasMore = $state(false);
  let commentPage = $state(1);
  let sortOrder = $state<'asc' | 'desc'>('asc');
  let syncingFirst = $state(false);
  let loadingMore = $state(false);
  let fetchError = $state<string | null>(null);
  let failedImgs = $state<Record<number, boolean>>({});

  // 楼中楼本地乐观赞状态
  let commentAgreedMap = $state<Record<number, boolean>>({});
  let commentAgreeDeltaMap = $state<Record<number, number>>({});
  let commentAgreeBusyMap = $state<Record<number, boolean>>({});
  let expandParentInCompact = $state(false);
  let deletedCount = $state(0);

  let lastOpenKey = '';
  let lastRefreshTick = 0;
  let lastScrolledCid: number | null = null;
  let fetchSeq = 0;

  $effect(() => {
    if (!open || !targetCid || targetCid <= 0) {
      lastScrolledCid = null;
      return;
    }
    const cid = targetCid;
    if (lastScrolledCid === cid) return;
    if (!sortedItems.some((c) => c.cid === cid)) return;
    lastScrolledCid = cid;
    requestAnimationFrame(() => {
      dialog?.querySelector(`[data-cid="${cid}"]`)?.scrollIntoView({ block: 'center', behavior: 'smooth' });
    });
  });

  const usableImages = $derived((post?.images ?? []).filter((m) => m.thumb_url || m.origin_url));
  const imageUrls = $derived(usableImages.map((m) => m.origin_url || m.thumb_url));

  const sortedItems = $derived.by(() => {
    const list = dedupeBy(items, (c) => c.cid);
    list.sort((a, b) => {
      const diff = (a.create_time || 0) - (b.create_time || 0);
      const cmp = diff !== 0 ? diff : a.cid - b.cid;
      return sortOrder === 'asc' ? cmp : -cmp;
    });
    return list;
  });

  const totalCount = $derived(
    Math.max(0, Math.max((post?.sub_comment_num ?? 0) - (onDeletedComment ? 0 : deletedCount), items.length)),
  );

  const effectiveThread = $derived.by<ThreadSummary | null>(() => {
    if (thread) return thread;
    if (!post) return null;
    return {
      tid,
      fid,
      fname: data.forum(fid)?.fname ?? '',
      title: '',
      snippet: '',
      author: {
        ...post.author,
        portrait: opPortrait || post.author.portrait,
      },
      reply_num: 0,
      view_num: 0,
      agree_num: 0,
      create_time: post.create_time,
      last_time: post.create_time,
      is_good: false,
      is_top: false,
      is_ad: false,
      images: [],
      videos: [],
      badges: [],
      display_mode: 'normal',
      filter_hit: null,
      review_item_id: null,
    };
  });

  function handleCommentDeleted(currentPost: PostItem, cid: number) {
    items = items.filter((item) => item.cid !== cid);
    deletedCount += 1;
    swrCache.invalidateComments(tid, currentPost.pid);
    onDeletedComment?.(cid);
  }

  function handleFloorDeleted(currentPost: PostItem) {
    swrCache.invalidateComments(tid, currentPost.pid);
    onclose();
    onDeletedFloor?.(currentPost.pid);
  }

  function parentFloorMenuItems(currentPost: PostItem) {
    if (!effectiveThread) return [];
    return postMenu(effectiveThread, currentPost, () => handleFloorDeleted(currentPost), {
      isThreadAuthor: isOp || currentPost.is_thread_author,
      onReply: onReplyFloor ? () => onReplyFloor(currentPost) : undefined,
    });
  }

  function commentMenuItems(currentPost: PostItem, comment: CommentItem) {
    if (!effectiveThread) return [];
    return postMenu(effectiveThread, comment, () => handleCommentDeleted(currentPost, comment.cid), {
      isThreadAuthor: Boolean(opPortrait) && comment.author.portrait === opPortrait,
      onReply: onReplyComment ? () => onReplyComment(currentPost, comment) : undefined,
    });
  }

  const floorNote = $derived(post ? data.noteOf(post.author) : null);
  const floorRemarks = $derived(
    floorNote ? [floorNote.alias, ...floorNote.tags].filter(Boolean) : [],
  );

  const floorMetaText = $derived.by(() => {
    if (!post) return '';
    const parts: string[] = [];
    const when = timeAgo(post.create_time);
    if (when) parts.push(when);
    if (post.author.ip_location && !readingPrefs.hideIpLocation) parts.push(post.author.ip_location);
    return parts.join(' · ');
  });


  const close = () => onclose();

  function openAuthor(author: AuthorBrief) {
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

  function shouldIgnoreReplyClick(event: MouseEvent): boolean {
    const selection = window.getSelection()?.toString();
    if (selection && selection.trim().length > 0) return true;
    if (event.target instanceof Element && event.target.closest('a, button, img, video, [data-no-reply]')) {
      return true;
    }
    return false;
  }

  function openImageAt(index: number) {
    if (failedImgs[index]) {
      failedImgs = { ...failedImgs, [index]: false };
      return;
    }
    if (onOpenImages) onOpenImages(imageUrls, index);
    else ui.lightbox = { images: imageUrls, index };
  }

  function mergeComments(base: CommentItem[], incoming: CommentItem[]): CommentItem[] {
    const seen = new Set<number>();
    const out: CommentItem[] = [];
    for (const item of [...base, ...incoming]) {
      if (seen.has(item.cid)) continue;
      seen.add(item.cid);
      out.push(item);
    }
    return out;
  }

  function seedAndFetch(currentPost: PostItem, forceInvalidate = false) {
    const seq = ++fetchSeq;
    const reqTid = tid;
    const reqPid = currentPost.pid;
    fetchError = null;

    if (forceInvalidate) {
      swrCache.invalidateComments(reqTid, reqPid);
    } else {
      const cached = swrCache.getComments(reqTid, reqPid);
      if (cached) {
        items = cached.items;
        hasMore = cached.has_more;
      } else {
        const preview = currentPost.comments ?? [];
        items = preview;
        hasMore = currentPost.sub_comment_num > preview.length;
      }
      commentPage = 1;
    }

    syncingFirst = true;
    const promise = forceInvalidate
      ? api
          .comments(reqTid, reqPid, 1)
          .then((res) => {
            if (seq === fetchSeq && res) swrCache.setComments(reqTid, reqPid, res);
            return res;
          })
          .catch(() => null)
      : swrCache.prefetchComments(reqTid, reqPid, accountId);

    void promise
      .then((res) => {
        if (seq !== fetchSeq) return;
        if (!res) {
          if (items.length === 0) fetchError = '楼中楼加载失败，点击重试';
          return;
        }
        items = forceInvalidate ? mergeComments(res.items, items) : res.items;
        hasMore = res.has_more;
        commentPage = 1;
      })
      .finally(() => {
        if (seq === fetchSeq) syncingFirst = false;
      });
  }

  async function loadMore() {
    if (!post || loadingMore || syncingFirst || !hasMore) return;
    const seq = fetchSeq;
    const nextPage = commentPage + 1;
    loadingMore = true;
    fetchError = null;
    try {
      const res = await api.comments(tid, post.pid, nextPage);
      if (seq !== fetchSeq) return;
      items = mergeComments(items, res.items);
      commentPage = nextPage;
      hasMore = res.has_more;
    } catch (e) {
      if (seq === fetchSeq) ui.toast(formatActionError('加载更多回复失败', e), 'danger');
    } finally {
      if (seq === fetchSeq) loadingMore = false;
    }
  }

  function handleScroll(e: Event) {
    const el = e.currentTarget as HTMLElement;
    if (!hasMore || loadingMore || syncingFirst) return;
    if (el.scrollHeight - el.scrollTop - el.clientHeight < 140) {
      void loadMore();
    }
  }

  async function toggleCommentAgree(comment: CommentItem) {
    const cid = comment.cid;
    if (!post || commentAgreeBusyMap[cid]) return;
    const resolvedAccount = accountId ?? null;
    if (!resolvedAccount && data.accounts.value.length === 0) {
      ui.toast('请先登录贴吧账号后再点赞', 'info');
      ui.openLogin();
      return;
    }
    const wasAgreed = Boolean(commentAgreedMap[cid]);
    const prevDelta = commentAgreeDeltaMap[cid] ?? 0;
    const nextAgreed = !wasAgreed;
    commentAgreedMap = { ...commentAgreedMap, [cid]: nextAgreed };
    commentAgreeDeltaMap = { ...commentAgreeDeltaMap, [cid]: prevDelta + (nextAgreed ? 1 : -1) };
    commentAgreeBusyMap = { ...commentAgreeBusyMap, [cid]: true };
    try {
      const res = await api.agreeThread(tid, {
        account_id: resolvedAccount,
        fid: fid || post.fid,
        pid: cid,
        is_comment: true,
        cancel: wasAgreed,
      });
      if (res.agreed !== nextAgreed) {
        commentAgreedMap = { ...commentAgreedMap, [cid]: res.agreed };
        commentAgreeDeltaMap = {
          ...commentAgreeDeltaMap,
          [cid]: prevDelta + (res.agreed === wasAgreed ? 0 : res.agreed ? 1 : -1),
        };
      }
    } catch (e) {
      commentAgreedMap = { ...commentAgreedMap, [cid]: wasAgreed };
      commentAgreeDeltaMap = { ...commentAgreeDeltaMap, [cid]: prevDelta };
      ui.toast(formatActionError(wasAgreed ? '取消点赞失败' : '点赞失败', e), 'danger');
    } finally {
      commentAgreeBusyMap = { ...commentAgreeBusyMap, [cid]: false };
    }
  }

  function commentMetaText(comment: CommentItem): string {
    const parts: string[] = [];
    const when = timeAgo(comment.create_time);
    if (when) parts.push(when);
    if (comment.author.ip_location && !readingPrefs.hideIpLocation) parts.push(comment.author.ip_location);
    return parts.join(' · ');
  }

  // 控制原生 <dialog> 与返回键层级栈
  $effect(() => {
    if (!open || !post || !dialog) {
      lastOpenKey = '';
      return;
    }
    // 由楼中楼打开档案时先让出浏览器顶层，关闭档案后恢复原来的楼层。
    if (ui.drawerOpen) return;
    const el = dialog;
    if (!el.open) el.showModal();
    const release = ui.pushLayer(id, close);
    return () => {
      release();
      if (el.open) el.close();
    };
  });

  // 打开或切换楼层：立即用缓存/预览 0ms 呈现，后台拉取完整第 1 页
  $effect(() => {
    if (!open || !post) return;
    const key = `${tid}:${post.pid}`;
    if (key === lastOpenKey) return;
    lastOpenKey = key;
    lastRefreshTick = refreshTick;
    failedImgs = {};
    sortOrder = 'asc';
    commentAgreedMap = {};
    commentAgreeDeltaMap = {};
    commentAgreeBusyMap = {};
    expandParentInCompact = false;
    deletedCount = 0;
    seedAndFetch(post, false);
    if (scroller) scroller.scrollTop = 0;
  });

  // 外部发完楼中楼后通过 refreshTick 触发缓存失效与静默刷新
  $effect(() => {
    if (!open || !post) return;
    if (refreshTick === lastRefreshTick) return;
    lastRefreshTick = refreshTick;
    seedAndFetch(post, true);
  });
</script>

{#if open && post}
  <dialog
    bind:this={dialog}
    aria-labelledby="{id}-title"
    data-testid="floor-comments-sheet"
    class="vv-dialog-sheet mx-auto mt-auto mb-0 h-[82dvh] max-h-[82dvh] w-full max-w-[680px] flex-col overflow-hidden rounded-t-2xl border border-b-0 border-line bg-panel p-0 text-ink shadow-pop outline-none open:flex animate-[sheet-in_.2s_cubic-bezier(.2,.8,.2,1)] md:my-auto md:h-[min(78dvh,720px)] md:max-h-[78dvh] md:w-[min(640px,calc(100vw-32px))] md:rounded-2xl md:border-b dark:ring-1 dark:ring-white/[0.06]"
    style:height={ui.shortViewport || ui.imeInset > 0 ? 'calc(var(--vvh, 100dvh) - 6px)' : undefined}
    style:max-height={ui.shortViewport || ui.imeInset > 0 ? 'calc(var(--vvh, 100dvh) - 6px)' : undefined}
    {@attach lockScrollBleed}
    oncancel={(e) => {
      e.preventDefault();
      close();
    }}
    onpointerdown={(e) => {
      if (e.target === dialog) close();
    }}
  >
    <!-- 移动端顶部把手提示 -->
    {#if !ui.shortViewport}
      <div class="flex shrink-0 justify-center pt-2 pb-0.5 md:hidden" aria-hidden="true">
        <span class="h-1 w-9 rounded-full bg-line-strong/80"></span>
      </div>
    {/if}

    <!-- 顶栏：居中标题，右侧关闭 -->
    <header class="grid shrink-0 grid-cols-[44px_1fr_44px] items-center border-b border-line/70 px-2 {ui.shortViewport ? 'py-1' : 'py-2'}">
      <div aria-hidden="true"></div>
      <h2 id="{id}-title" class="truncate text-center text-[15px] font-semibold text-ink">
        {post.floor}楼的回复
      </h2>
      <button
        type="button"
        class="btn btn-quiet btn-icon mx-auto size-9 rounded-full text-ink-2 hover:text-ink"
        aria-label="关闭"
        onclick={close}
      >
        <X size={18} />
      </button>
    </header>

    <!-- 可滚动内容区：楼层原话 + 分隔统计栏 + 楼中楼列表 -->
    <div
      bind:this={scroller}
      class="min-h-0 flex-1 overflow-y-auto overscroll-contain"
      onscroll={handleScroll}
    >
      <!-- 楼层原话区：短视口/软键盘模式下默认折叠为单行摘要，避免挤压楼中楼回复可视区 -->
      {#if ui.shortViewport && !expandParentInCompact}
        <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
        <section
          class="flex items-center gap-2 border-b border-line/50 px-3 py-1.5"
          aria-label="原楼层内容"
          oncontextmenu={(e) => {
            const menu = parentFloorMenuItems(post);
            if (menu.length) openContextMenu(e, menu, { header: contentMenuHeader(post) });
          }}
          {@attach attachLongPress({
            onTrigger: ({ x, y }) => {
              const menu = parentFloorMenuItems(post);
              if (menu.length) openMenuAt(x, y, menu, { header: contentMenuHeader(post) });
            },
          })}
        >
          <AuthorAvatar author={post.author} size={24} />
          <div class="min-w-0 flex-1">
            <p class="truncate text-xs text-ink-2">
              <span class="font-medium text-ink">{post.author.nick_name || post.author.user_name || '匿名'}</span>
              <span class="mx-1 text-ink-3">·</span>
              <span>{post.content.trim() || (post.images?.length ? '[图片]' : '原楼层内容')}</span>
            </p>
          </div>
          <button
            type="button"
            class="btn btn-quiet h-8 min-h-8 shrink-0 px-2 text-xs text-accent-text"
            onclick={() => (expandParentInCompact = true)}
          >
            展开
          </button>
        </section>
      {:else}
        <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
        <section
          class="{ui.shortViewport ? 'px-3 py-2' : 'px-4 py-3.5'}"
          aria-label="原楼层内容"
          oncontextmenu={(e) => {
            const menu = parentFloorMenuItems(post);
            if (menu.length) openContextMenu(e, menu, { header: contentMenuHeader(post) });
          }}
          {@attach attachLongPress({
            onTrigger: ({ x, y }) => {
              const menu = parentFloorMenuItems(post);
              if (menu.length) openMenuAt(x, y, menu, { header: contentMenuHeader(post) });
            },
          })}
        >
          {#if ui.shortViewport}
            <div class="mb-1 flex justify-end">
              <button
                type="button"
                class="btn btn-quiet h-8 min-h-8 px-2 text-xs text-accent-text"
                onclick={() => (expandParentInCompact = false)}
              >
                收起原楼层
              </button>
            </div>
          {/if}
        <div class="flex items-start gap-2.5">
          <AuthorAvatar author={post.author} size={36} />
          <div class="min-w-0 flex-1">
            <div class="flex items-center justify-between gap-2">
              <div class="flex min-w-0 flex-wrap items-center gap-x-1.5 gap-y-0.5 text-[13.5px]">
                <button
                  type="button"
                  class="min-w-0 truncate rounded text-left font-medium text-ink hover:text-accent-text"
                  onclick={() => openAuthor(post.author)}
                >
                  {displayName(post.author)}
                </button>
                {#if hasInvisibleNickname(post.author)}
                  <span class="inline-flex h-4 shrink-0 items-center rounded-full bg-warn-soft px-1.5 text-[10px] leading-none font-medium whitespace-nowrap text-warn-text">隐形昵称</span>
                {/if}
                {#if post.author.level > 0}
                  <span class="lv-diamond {levelTier(post.author.level)}" title="本吧 Lv.{post.author.level}">
                    <span>{post.author.level}</span>
                  </span>
                {/if}
                {#if isOp || post.is_thread_author}
                  <Badge tone="info">楼主</Badge>
                {/if}
                {#if post.author.is_bawu}
                  <Badge tone="success">吧务</Badge>
                {/if}
                {#if floorNote && floorRemarks.length}
                  <button
                    type="button"
                    class="inline-flex h-5 max-w-40 min-w-0 items-center rounded-md px-1.5 text-xs"
                    style:--c={noteColor(floorNote.color)}
                    style:background="color-mix(in srgb, var(--c) 13%, transparent)"
                    style:color="color-mix(in srgb, var(--c) 68%, var(--ink))"
                    title={floorNote.memo || '你的备注'}
                    onclick={() => {
                      data.seedUser({
                        portrait: post.author.portrait,
                        nick_name: post.author.nick_name,
                        user_name: post.author.user_name,
                        avatar_url: post.author.avatar_url,
                        ip_location: post.author.ip_location,
                        level: post.author.level,
                        is_bawu: post.author.is_bawu,
                      });
                      ui.openProfile(post.author.portrait);
                    }}
                  >
                    <span class="truncate">{floorRemarks.join(' · ')}</span>
                  </button>
                {/if}
              </div>

              <div class="flex shrink-0 items-center gap-0.5" data-no-reply>
                <button
                  type="button"
                  data-testid="sheet-floor-agree-btn"
                  class="inline-flex h-7 shrink-0 items-center gap-1 rounded-full px-2 text-xs tabular-nums transition-colors hover:bg-press max-md:min-h-9 max-md:min-w-9 max-md:justify-center pointer-coarse:min-h-9 pointer-coarse:min-w-9 pointer-coarse:justify-center {agreedFloor
                    ? 'font-medium text-accent-text'
                    : 'text-ink-3 hover:text-ink'}"
                  aria-pressed={agreedFloor}
                  aria-label={agreedFloor ? '取消点赞该楼层' : '点赞该楼层'}
                  onclick={() => onAgreeFloor?.(post)}
                >
                  <ThumbsUp size={14} class={agreedFloor ? 'fill-current' : ''} />
                  {#if floorAgreeCount > 0}
                    <span>{countText(floorAgreeCount)}</span>
                  {/if}
                </button>
                <button
                  type="button"
                  data-testid="sheet-floor-more-btn"
                  class="inline-flex size-7 shrink-0 items-center justify-center rounded-full text-ink-3 transition-colors hover:bg-press hover:text-ink max-md:size-9 pointer-coarse:size-9"
                  aria-label="更多操作"
                  onclick={(e) => {
                    const menu = parentFloorMenuItems(post);
                    if (menu.length) openMenu(e, menu, { header: contentMenuHeader(post) });
                  }}
                >
                  <MoreHorizontal size={15} />
                </button>
              </div>
            </div>

            <div class="read mt-2 text-[15px] leading-relaxed text-ink">
              <RichText text={post.content} />
            </div>

            {#if usableImages.length}
              <div class="mt-2.5 grid max-w-[420px] gap-1.5 {usableImages.length === 1 ? 'grid-cols-1 max-w-[260px]' : usableImages.length === 2 || usableImages.length === 4 ? 'grid-cols-2' : 'grid-cols-3'}">
                {#each usableImages as img, i (i)}
                  <button
                    type="button"
                    class="relative aspect-4/3 w-full overflow-hidden rounded-lg bg-sunken ring-1 ring-line transition-opacity hover:opacity-90"
                    aria-label={failedImgs[i] ? `重新加载第 ${i + 1} 张图片` : `放大第 ${i + 1} 张图片`}
                    onclick={() => openImageAt(i)}
                  >
                    <Picture
                      cover
                      src={img.thumb_url || img.origin_url}
                      bind:failed={() => failedImgs[i] ?? false, (v) => (failedImgs = { ...failedImgs, [i]: v })}
                    />
                  </button>
                {/each}
              </div>
            {/if}

            {#if post.videos?.length}
              <div class="mt-2.5 space-y-2" data-no-reply>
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

            {#if floorMetaText}
              <p class="mt-2 text-xs text-ink-3 tabular-nums" title={fullTime(post.create_time)}>
                {floorMetaText}
              </p>
            {/if}
          </div>
        </div>
      </section>
      {/if}

      <!-- 浅灰分隔带 -->
      <div class="h-2 border-y border-line/60 bg-sunken/80" aria-hidden="true"></div>

      <!-- 楼中楼统计与排序栏 -->
      <div class="sticky top-0 z-10 flex items-center justify-between gap-2 border-b border-line/60 bg-panel/95 px-4 py-2.5 backdrop-blur-sm">
        <div class="flex items-center gap-2 text-[13.5px] font-medium text-ink">
          <span class="tabular-nums">{totalCount}条楼中楼</span>
          {#if syncingFirst}
            <LoaderCircle size={13} class="animate-spin text-ink-3" aria-label="正在同步最新回复" />
          {/if}
        </div>
        <div
          class="inline-flex shrink-0 items-center rounded-full bg-sunken p-0.5 text-xs"
          role="group"
          aria-label="楼中楼排序"
        >
          <button
            type="button"
            class="rounded-full px-2.5 py-1 transition-colors max-md:min-h-9 max-md:px-3 pointer-coarse:min-h-9 pointer-coarse:px-3 {sortOrder === 'asc'
              ? 'bg-panel font-medium text-ink shadow-xs'
              : 'text-ink-3 hover:text-ink'}"
            aria-pressed={sortOrder === 'asc'}
            onclick={() => (sortOrder = 'asc')}
          >
            最早
          </button>
          <button
            type="button"
            class="rounded-full px-2.5 py-1 transition-colors max-md:min-h-9 max-md:px-3 pointer-coarse:min-h-9 pointer-coarse:px-3 {sortOrder === 'desc'
              ? 'bg-panel font-medium text-ink shadow-xs'
              : 'text-ink-3 hover:text-ink'}"
            aria-pressed={sortOrder === 'desc'}
            onclick={() => (sortOrder = 'desc')}
          >
            最新
          </button>
        </div>
      </div>

      <!-- 楼中楼列表 -->
      <div class="divide-y divide-line/60 px-4">
        {#if sortedItems.length}
          {#each sortedItems as c, __i (uniqueKey(c.cid, __i))}
            {const cAgreed = $derived(Boolean(commentAgreedMap[c.cid]))}
            {const cDelta = $derived(commentAgreeDeltaMap[c.cid] ?? 0)}
            {const cBusy = $derived(Boolean(commentAgreeBusyMap[c.cid]))}
            {const cMeta = $derived(commentMetaText(c))}
            <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
            <div
              data-cid={c.cid}
              class="flex gap-2.5 py-3 transition-colors {onReplyComment ? 'cursor-pointer active:bg-hover/40' : ''} {targetCid === c.cid ? '-mx-2 rounded-lg bg-accent-soft px-2 ring-1 ring-accent/30' : ''}"
              onclick={(e) => {
                if (!onReplyComment || shouldIgnoreReplyClick(e)) return;
                onReplyComment(post, c);
              }}
              oncontextmenu={(e) => {
                const menu = commentMenuItems(post, c);
                if (menu.length) openContextMenu(e, menu, { header: contentMenuHeader(c) });
              }}
              {@attach attachLongPress({
                onTrigger: ({ x, y }) => {
                  const menu = commentMenuItems(post, c);
                  if (menu.length) openMenuAt(x, y, menu, { header: contentMenuHeader(c) });
                },
              })}
            >
              <button
                type="button"
                class="h-fit shrink-0 rounded-full transition-opacity hover:opacity-85"
                aria-label="查看 {displayName(c.author)} 的档案"
                onclick={() => openAuthor(c.author)}
              >
                <Avatar src={c.author.avatar_url} name={displayName(c.author)} size={32} />
              </button>

              <div class="min-w-0 flex-1">
                <div class="flex items-start justify-between gap-2">
                  <div class="flex min-w-0 flex-wrap items-center gap-x-1.5 gap-y-0.5 text-[13px]">
                    <button
                      type="button"
                      class="relative min-w-0 truncate rounded text-left font-medium text-ink-2 hover:text-accent-text max-md:before:absolute max-md:before:-inset-y-2 max-md:before:inset-x-0 pointer-coarse:before:absolute pointer-coarse:before:-inset-y-2 pointer-coarse:before:inset-x-0"
                      onclick={() => openAuthor(c.author)}
                    >
                      {displayName(c.author)}
                    </button>
                    {#if hasInvisibleNickname(c.author)}
                      <span class="inline-flex h-4 shrink-0 items-center rounded-full bg-warn-soft px-1.5 text-[10px] leading-none font-medium whitespace-nowrap text-warn-text">隐形昵称</span>
                    {/if}
                    {#if c.author.level > 0}
                      <span class="lv-diamond {levelTier(c.author.level)}" title="本吧 Lv.{c.author.level}">
                        <span>{c.author.level}</span>
                      </span>
                    {/if}
                    {#if opPortrait && c.author.portrait === opPortrait}
                      <Badge tone="info">楼主</Badge>
                    {/if}
                    {#if c.author.is_bawu}
                      <Badge tone="success">吧务</Badge>
                    {/if}
                    {#each c.badges as badge, i (i)}
                      <Badge tone={badge.tone}>{badge.label}</Badge>
                    {/each}
                  </div>

                  <div class="flex shrink-0 items-center gap-0.5" data-no-reply>
                    <button
                      type="button"
                      data-testid="sheet-comment-agree-btn"
                      class="inline-flex h-7 items-center gap-1 rounded-full px-1.5 text-xs tabular-nums transition-colors hover:bg-press max-md:min-h-9 max-md:min-w-9 max-md:justify-center max-md:px-2 pointer-coarse:min-h-9 pointer-coarse:min-w-9 pointer-coarse:justify-center pointer-coarse:px-2 {cAgreed
                        ? 'font-medium text-accent-text'
                        : 'text-ink-3 hover:text-ink'}"
                      aria-pressed={cAgreed}
                      aria-busy={cBusy}
                      aria-label={cAgreed ? '取消点赞' : '点赞'}
                      onclick={() => void toggleCommentAgree(c)}
                    >
                      <ThumbsUp size={13} class={cAgreed ? 'fill-current' : ''} />
                      {#if cDelta > 0}
                        <span>{countText(cDelta)}</span>
                      {/if}
                    </button>
                    <button
                      type="button"
                      class="inline-flex size-7 items-center justify-center rounded-full text-ink-3 transition-colors hover:bg-press hover:text-ink max-md:size-9 pointer-coarse:size-9"
                      aria-label="回复 {displayName(c.author)}"
                      onclick={() => onReplyComment?.(post, c)}
                    >
                      <MessageSquare size={13} />
                    </button>
                    <button
                      type="button"
                      data-testid="comment-more-btn"
                      class="inline-flex size-7 items-center justify-center rounded-full text-ink-3 transition-colors hover:bg-press hover:text-ink max-md:size-9 pointer-coarse:size-9"
                      aria-label="更多操作"
                      onclick={(e) => {
                        const menu = commentMenuItems(post, c);
                        if (menu.length) openMenu(e, menu, { header: contentMenuHeader(c) });
                      }}
                    >
                      <MoreHorizontal size={14} />
                    </button>
                  </div>
                </div>

                <div class="read mt-1 text-[14.5px] leading-relaxed text-ink">
                  {#if c.reply_to_name}
                    <span class="text-ink-3">回复 </span><button
                      type="button"
                      class="relative z-10 inline rounded font-medium text-ink-2 hover:text-accent-text hover:underline disabled:cursor-default disabled:no-underline disabled:hover:text-ink-2 max-md:before:absolute max-md:before:-inset-y-1.5 max-md:before:inset-x-0 pointer-coarse:before:absolute pointer-coarse:before:-inset-y-1.5 pointer-coarse:before:inset-x-0"
                      disabled={!c.reply_to_portrait}
                      onclick={() => {
                        if (!c.reply_to_portrait) return;
                        data.seedUser({ portrait: c.reply_to_portrait, nick_name: c.reply_to_name ?? undefined });
                        ui.openProfile(c.reply_to_portrait);
                      }}
                    >{isVisuallyBlankName(c.reply_to_name) ? '隐形昵称' : c.reply_to_name}</button><span class="text-ink-3">：</span>
                  {/if}<RichText text={stripReplyPrefix(c.content, c.reply_to_name)} />
                </div>

                {#if pendingIds[c.cid]}
                  <p class="mt-1 text-xs text-ink-3">发送中…</p>
                {:else if cMeta}
                  <p class="mt-1 text-xs text-ink-3 tabular-nums" title={fullTime(c.create_time)}>
                    {cMeta}
                  </p>
                {/if}
              </div>
            </div>
          {/each}
        {:else if syncingFirst}
          <div class="flex items-center justify-center gap-2 py-10 text-sm text-ink-3">
            <LoaderCircle size={16} class="animate-spin" />
            <span>正在加载楼中楼…</span>
          </div>
        {:else if fetchError}
          <div class="flex flex-col items-center justify-center gap-2.5 py-10 text-center text-sm text-ink-3">
            <button
              type="button"
              class="min-h-10 rounded-full bg-sunken px-4 py-1.5 text-xs font-medium text-ink hover:bg-hover"
              onclick={() => seedAndFetch(post, true)}
            >
              {fetchError}
            </button>
          </div>
        {:else}
          <div class="py-10 text-center text-sm text-ink-3">暂无楼中楼</div>
        {/if}
      </div>

      <!-- 底部加载更多 / 到底提示 -->
      {#if sortedItems.length}
        <div class="flex items-center justify-center py-4 text-xs text-ink-3">
          {#if loadingMore}
            <span class="inline-flex items-center gap-1.5">
              <LoaderCircle size={13} class="animate-spin" />
              <span>正在加载更多回复…</span>
            </span>
          {:else if hasMore}
            <button
              type="button"
              class="rounded-full bg-sunken px-4 py-1.5 font-medium text-ink-2 transition-colors hover:bg-hover hover:text-ink"
              onclick={() => void loadMore()}
            >
              加载更多回复
            </button>
          {:else if !syncingFirst}
            <span>已显示全部回复</span>
          {/if}
        </div>
      {/if}
    </div>

    <!-- 底部常驻快捷回复条 -->
    <footer
      class="shrink-0 border-t border-line/70 bg-panel px-4 {ui.shortViewport
        ? 'pt-1.5 pb-[max(6px,env(safe-area-inset-bottom))]'
        : 'pt-2.5 pb-[max(10px,env(safe-area-inset-bottom))]'}"
    >
      <button
        type="button"
        data-testid="sheet-quick-reply-btn"
        class="flex {ui.shortViewport ? 'h-9' : 'h-10'} w-full items-center justify-between gap-2 rounded-full border border-line bg-sunken px-4 text-left text-sm text-ink-3 transition-colors hover:bg-hover active:scale-[0.99]"
        onclick={() => onReplyFloor?.(post)}
      >
        <span class="truncate">回复 {post.floor}楼…</span>
        <Smile size={18} class="shrink-0 text-ink-2" />
      </button>
    </footer>
  </dialog>
{/if}
