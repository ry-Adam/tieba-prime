<script lang="ts">
  import ChevronRight from 'lucide-svelte/icons/chevron-right';
  import Ellipsis from 'lucide-svelte/icons/ellipsis';
  import MessageSquare from 'lucide-svelte/icons/message-square';
  import Share2 from 'lucide-svelte/icons/share-2';
  import ThumbsUp from 'lucide-svelte/icons/thumbs-up';
  import X from 'lucide-svelte/icons/x';
  import AuthorAvatar from '$lib/components/browse/AuthorAvatar.svelte';
  import { postMenu, threadMenu } from '$lib/components/browse/content-menu';
  import ImageGrid from '$lib/components/browse/ImageGrid.svelte';
  import RichText from '$lib/components/browse/RichText.svelte';
  import VideoPlayer from '$lib/components/browse/VideoPlayer.svelte';
  import Avatar from '$lib/components/ui/Avatar.svelte';
  import Badge from '$lib/components/ui/Badge.svelte';
  import { openMenu } from '$lib/components/ui/Menu.svelte';
  import { data } from '$lib/stores/data.svelte';
  import { readingPrefs } from '$lib/stores/prefs.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import type { AuthorBrief, MediaItem, PostItem, ThreadSummary, VideoMedia } from '$lib/types';
  import { uniqueKey } from '$lib/utils/dedupe';
  import {
    countText,
    displayName,
    forumTitle,
    fullTime,
    hasInvisibleNickname,
    levelTier,
    timeAgo,
  } from '$lib/utils/format';

  interface Props {
    thread: ThreadSummary | undefined;
    opPost: PostItem | null;
    opDisplayAuthor: AuthorBrief | null;
    opDisplayTitle: string;
    opDisplayFname: string;
    opDisplayFid: number;
    opDisplayIsGood: boolean;
    opDisplayIsTop: boolean;
    opDisplayViewNum: number;
    opDisplayReplyNum: number;
    opDisplayTime: number;
    opDisplayText: string;
    opDisplayImages: MediaItem[];
    opVideos: VideoMedia[];
    forumAvatar: string;
    hasOfflineSnapshot: boolean;
    resumeFloor: number | null;
    opAgreed: boolean;
    opAgreeCount: number;
    onJumpResume: (floor: number) => void;
    onDismissResume: () => void;
    onOpenHeaderForum: () => void;
    onCloseTab: () => void;
    onShare: () => void;
    onReply: () => void;
    onAgree: () => void;
  }

  let {
    thread,
    opPost,
    opDisplayAuthor,
    opDisplayTitle,
    opDisplayFname,
    opDisplayFid,
    opDisplayIsGood,
    opDisplayIsTop,
    opDisplayViewNum,
    opDisplayReplyNum,
    opDisplayTime,
    opDisplayText,
    opDisplayImages,
    opVideos,
    forumAvatar,
    hasOfflineSnapshot,
    resumeFloor,
    opAgreed,
    opAgreeCount,
    onJumpResume,
    onDismissResume,
    onOpenHeaderForum,
    onCloseTab,
    onShare,
    onReply,
    onAgree,
  }: Props = $props();
</script>

{#if resumeFloor}
  <div class="flex items-center justify-between gap-2 border-b border-line bg-accent-soft/60 px-5 py-1.5 text-xs text-ink max-md:px-4">
    <span>上次读到第 <strong class="tabular-nums">{resumeFloor}</strong> 楼</span>
    <div class="flex items-center gap-2.5">
      <button
        type="button"
        class="font-medium text-accent-text hover:underline"
        onclick={() => {
          const target = resumeFloor;
          onDismissResume();
          onJumpResume(target);
        }}
      >
        跳过去
      </button>
      <button type="button" class="text-ink-3 hover:text-ink" aria-label="关闭提示" onclick={onDismissResume}>
        <X size={13} />
      </button>
    </div>
  </div>
{/if}

<!-- 主楼（1楼）：预览态与完成态共用同一 DOM 树，原位补齐字段，避免卸载重建与布局跳变 -->
<section
  class="bg-panel px-5 pt-4 pb-2 max-md:px-3.5 max-md:pt-3 max-md:pb-1.5"
  data-testid={thread ? 'thread-op-section' : 'thread-op-preview'}
  data-state={thread ? 'loaded' : 'preview'}
>
  {#if !ui.mobile || opDisplayIsGood || opDisplayIsTop || hasOfflineSnapshot}
    <div class="mb-3 flex flex-wrap items-center justify-between gap-2">
      {#if !ui.mobile}
        {#if opDisplayFname}
          <button
            type="button"
            class="inline-flex max-w-[75%] items-center gap-2 rounded-full bg-sunken/85 py-1 pr-3 pl-1 text-xs font-medium text-ink transition-colors hover:bg-hover disabled:pointer-events-none"
            disabled={!opDisplayFid}
            onclick={onOpenHeaderForum}
          >
            <Avatar src={forumAvatar} name={opDisplayFname} seed={String(opDisplayFid || opDisplayFname)} size={20} square />
            <span class="truncate">{forumTitle(opDisplayFname)}</span>
            <ChevronRight size={12} class="shrink-0 text-ink-3" />
          </button>
        {:else}
          <span class="h-7 w-28 animate-pulse rounded-full bg-sunken"></span>
        {/if}
      {/if}
      <div class="flex items-center gap-1.5">
        {#if hasOfflineSnapshot}
          <span class="rounded-full bg-accent-soft px-2 py-0.5 text-[11px] font-medium text-accent-text">离线存档</span>
        {/if}
        {#if opDisplayIsGood}<Badge tone="danger">精</Badge>{/if}
        {#if opDisplayIsTop}<Badge tone="warn">置顶</Badge>{/if}
      </div>
    </div>
  {/if}

  <!-- 楼主信息行：38px 头像 + 昵称 + 蓝色楼主徽章 + 等级 + 时间/IP + 更多菜单 -->
  <div class="flex items-center gap-2.5">
    {#if opDisplayAuthor}
      <AuthorAvatar author={opDisplayAuthor} size={38} />
      <div class="min-w-0 flex-1">
        <div class="flex items-center gap-1.5">
          <button
            type="button"
            class="truncate text-left text-sm font-semibold text-ink hover:text-accent-text disabled:pointer-events-none"
            disabled={!opDisplayAuthor.portrait}
            onclick={() => {
              if (!opDisplayAuthor.portrait) return;
              data.seedUser({
                portrait: opDisplayAuthor.portrait,
                nick_name: opDisplayAuthor.nick_name,
                user_name: opDisplayAuthor.user_name,
                avatar_url: opDisplayAuthor.avatar_url,
                level: opDisplayAuthor.level,
                ip_location: opDisplayAuthor.ip_location,
                is_bawu: opDisplayAuthor.is_bawu,
                local_note: opDisplayAuthor.local_note,
              });
              ui.openProfile(opDisplayAuthor.portrait);
            }}>{displayName(opDisplayAuthor)}</button
          >
          {#if hasInvisibleNickname(opDisplayAuthor)}
            <span class="inline-flex h-4 shrink-0 items-center rounded-full bg-warn-soft px-1.5 text-[10px] leading-none font-medium whitespace-nowrap text-warn-text">隐形昵称</span>
          {/if}
          {#if opDisplayAuthor.level > 0}
            <span class="lv-diamond {levelTier(opDisplayAuthor.level)} shrink-0" title="本吧等级 Lv.{opDisplayAuthor.level}">
              <span>{opDisplayAuthor.level}</span>
            </span>
          {/if}
          <Badge tone="info">楼主</Badge>
        </div>
        <div class="mt-0.5 flex min-h-4 flex-wrap items-center gap-x-1.5 text-[11px] leading-4 text-ink-3 tabular-nums">
          {#if opDisplayTime}
            <time title={fullTime(opDisplayTime)}>{timeAgo(opDisplayTime)}</time>
          {/if}
          {#if opDisplayAuthor.ip_location && !readingPrefs.hideIpLocation}
            {#if opDisplayTime}<span aria-hidden="true">·</span>{/if}
            <span>{opDisplayAuthor.ip_location}</span>
          {/if}
          {#if thread || opDisplayViewNum > 0}
            <span class="max-md:hidden" aria-hidden="true">·</span>
            <span class="max-md:hidden">{countText(opDisplayViewNum)} 浏览</span>
          {/if}
        </div>
      </div>
      <button
        type="button"
        class="btn btn-quiet btn-icon size-8 shrink-0 text-ink-3 hover:text-ink disabled:opacity-40"
        aria-label="主楼更多操作"
        disabled={!thread}
        onclick={(e) => {
          if (!thread) return;
          openMenu(e, opPost ? postMenu(thread, opPost, onCloseTab) : threadMenu(thread, onCloseTab));
        }}
      >
        <Ellipsis size={16} />
      </button>
    {:else}
      <span class="size-[38px] shrink-0 animate-pulse rounded-full bg-sunken"></span>
      <div class="min-w-0 flex-1">
        <div class="flex h-5 items-center"><span class="h-4 w-24 animate-pulse rounded-sm bg-sunken"></span></div>
        <div class="mt-0.5 flex min-h-4 items-center"><span class="h-3 w-32 animate-pulse rounded-sm bg-sunken"></span></div>
      </div>
      <span class="size-8 shrink-0" aria-hidden="true"></span>
    {/if}
  </div>

  {#if opDisplayTitle}
    <h1 class="mt-3 text-[18px] leading-snug font-bold text-ink text-pretty" data-testid="thread-title">
      <RichText text={opDisplayTitle} />
    </h1>
  {:else}
    <div class="mt-3 flex h-[25px] items-center"><span class="h-5 w-4/5 animate-pulse rounded-sm bg-sunken"></span></div>
  {/if}

  {#if opDisplayText.trim()}
    <div class="read mt-2.5 text-[length:var(--read-body-size,13.5px)] leading-[var(--read-line-height,1.55)] text-ink">
      <p class="whitespace-pre-wrap break-words"><RichText text={opDisplayText} /></p>
    </div>
  {:else if !opPost && !opDisplayImages.length}
    <div class="mt-2.5 space-y-2 py-0.5" aria-hidden="true">
      <span class="block h-4 w-full animate-pulse rounded-sm bg-sunken"></span>
      <span class="block h-4 w-3/4 animate-pulse rounded-sm bg-sunken"></span>
    </div>
  {/if}

  {#if opDisplayImages.length}
    <div class="mt-2.5">
      <ImageGrid images={opDisplayImages} eager />
    </div>
  {/if}

  {#if opVideos.length}
    <div class="mt-2.5 space-y-2.5">
      {#each opVideos as v, __i (uniqueKey(v.url, __i))}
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

  <!-- 主楼互动行（三列清爽均分，仿官方 App） -->
  <div class="mt-4 grid grid-cols-3 border-t border-line/60 pt-1">
    <button
      type="button"
      class="flex h-9 items-center justify-center gap-1.5 rounded-lg text-xs font-medium text-ink-2 transition-colors hover:bg-hover hover:text-ink disabled:pointer-events-none"
      data-testid="op-share-btn"
      disabled={!thread}
      onclick={onShare}
    >
      <Share2 size={15} />
      <span>分享</span>
    </button>
    <button
      type="button"
      class="flex h-9 items-center justify-center gap-1.5 rounded-lg text-xs font-medium text-ink-2 transition-colors hover:bg-hover hover:text-ink tabular-nums disabled:pointer-events-none"
      data-testid="op-reply-btn"
      disabled={!thread}
      onclick={onReply}
    >
      <MessageSquare size={15} />
      <span>{opDisplayReplyNum > 0 ? countText(opDisplayReplyNum) : '回复'}</span>
    </button>
    <button
      type="button"
      class="flex h-9 items-center justify-center gap-1.5 rounded-lg text-xs font-medium transition-colors hover:bg-hover disabled:pointer-events-none {opAgreed
        ? 'text-accent-text'
        : 'text-ink-2 hover:text-ink'}"
      data-testid="op-agree-btn"
      disabled={!thread}
      aria-pressed={opAgreed}
      onclick={onAgree}
    >
      <ThumbsUp size={15} class={opAgreed ? 'fill-current' : ''} />
      <span class="tabular-nums">{opAgreeCount > 0 ? countText(opAgreeCount) : '点赞'}</span>
    </button>
  </div>
</section>
