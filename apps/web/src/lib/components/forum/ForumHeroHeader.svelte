<script lang="ts">
  import Check from 'lucide-svelte/icons/check';
  import Ellipsis from 'lucide-svelte/icons/ellipsis';
  import Globe from 'lucide-svelte/icons/globe';
  import MessageSquarePlus from 'lucide-svelte/icons/message-square-plus';
  import Pin from 'lucide-svelte/icons/pin';
  import Plus from 'lucide-svelte/icons/plus';
  import Search from 'lucide-svelte/icons/search';
  import ShieldCheck from 'lucide-svelte/icons/shield-check';
  import Sparkles from 'lucide-svelte/icons/sparkles';
  import Trash2 from 'lucide-svelte/icons/trash-2';
  import { openWebUrl, webUrl } from '$lib/actions';
  import Avatar from '$lib/components/ui/Avatar.svelte';
  import { openMenu } from '$lib/components/ui/Menu.svelte';
  import { data } from '$lib/stores/data.svelte';
  import type { Forum, ForumUserLevel } from '$lib/types';
  import { forumTitle, levelTier } from '$lib/utils/format';
  import { bawuRole } from '$lib/utils/labels';

  interface Props {
    fid: number;
    forum: Forum | undefined;
    tabTitle: string;
    displayFname: string;
    displayAvatar: string;
    displayLevel: number;
    forumMetaParts: string[];
    userLevel: ForumUserLevel | null;
    managed: boolean;
    pendingAppeals: number;
    onOpenModeration: () => void;
    isFollowed: boolean;
    localFollowed: boolean | null;
    followLoading: boolean;
    signedToday: boolean;
    signLoading: boolean;
    coldSkeleton: boolean;
    onOpenNewThread: () => void;
    onOpenSearch: () => void;
    onToggleFollow: () => void;
    onSignIn: () => void;
    onOpenAnalysis: () => void;
    onOpenOriginal: (forum: Forum) => void;
    onRemove: (forum: Forum) => void;
  }

  let {
    fid,
    forum,
    tabTitle,
    displayFname,
    displayAvatar,
    displayLevel,
    forumMetaParts,
    userLevel,
    managed,
    pendingAppeals,
    onOpenModeration,
    isFollowed,
    localFollowed,
    followLoading,
    signedToday,
    signLoading,
    coldSkeleton,
    onOpenNewThread,
    onOpenSearch,
    onToggleFollow,
    onSignIn,
    onOpenAnalysis,
    onOpenOriginal,
    onRemove,
  }: Props = $props();

  function openMoreMenu(e: MouseEvent) {
    openMenu(e, [
      { label: '搜本吧帖子', icon: Search, run: onOpenSearch },
      {
        label: isFollowed ? '取消关注本吧' : '关注本吧',
        icon: isFollowed ? Check : Plus,
        run: onToggleFollow,
      },
      ...(data.showModTools && managed
        ? [{ label: '本吧历史分析口径', icon: Sparkles, run: onOpenAnalysis }]
        : []),
      ...(forum
        ? [
            {
              label: forum.is_pinned ? '取消置顶' : '在列表里置顶',
              icon: Pin,
              run: () => void data.updateForum(forum.fid, { is_pinned: !forum.is_pinned }),
            },
            { label: '网页版打开本吧', icon: Globe, run: () => onOpenOriginal(forum) },
            { label: '从列表移除', icon: Trash2, danger: true, separated: true, run: () => onRemove(forum) },
          ]
        : [
            {
              label: '网页版打开本吧',
              icon: Globe,
              run: () => openWebUrl(webUrl.forum(displayFname), undefined, forumTitle(displayFname)),
            },
          ]),
    ]);
  }
</script>

{#snippet moderationButton()}
  {#if managed}
    <button
      type="button"
      class="btn btn-quiet min-h-8 shrink-0 gap-1 rounded-full border border-line px-2.5 text-xs max-md:min-h-9"
      aria-label={pendingAppeals > 0 ? `吧务，${pendingAppeals} 条待审申诉` : '吧务'}
      onclick={onOpenModeration}
    >
      吧务
      {#if pendingAppeals > 0}
        <span class="size-1.5 rounded-full bg-danger" aria-hidden="true"></span>
      {/if}
    </button>
  {/if}
{/snippet}


{#if coldSkeleton}
  <header
    class="mb-2.5 overflow-hidden rounded-xl border border-line bg-panel max-md:mb-0 max-md:rounded-none max-md:border-x-0 max-md:border-t-0"
    data-testid="forum-cold-skeleton"
    aria-busy="true"
  >
    <div class="h-8 bg-gradient-to-r from-accent-soft/90 via-accent-soft/40 to-transparent max-md:hidden" aria-hidden="true"></div>
    <div class="flex flex-wrap items-center gap-2.5 px-4 pt-2 pb-2.5 @max-[560px]:flex-col @max-[560px]:items-stretch @max-[560px]:gap-2 max-md:px-3.5 max-md:py-2">
      <div class="flex min-w-0 flex-1 items-center gap-3 max-md:gap-2.5">
        <div class="shrink-0 md:-mt-5 md:rounded-xl md:bg-panel md:p-0.5 md:shadow-sm">
          <span class="block size-[52px] animate-pulse rounded-xl bg-sunken max-md:size-10"></span>
        </div>
        <div class="min-w-0 flex-1 space-y-1.5">
          <div class="flex items-center gap-2">
            {#if tabTitle}
              <h2 class="truncate text-[18px] leading-tight font-semibold tracking-tight text-ink max-md:text-[16px]">
                {forumTitle(tabTitle)}
              </h2>
            {:else}
              <span class="block h-5 w-28 animate-pulse rounded-sm bg-sunken"></span>
            {/if}
          </div>
          <span class="block h-3.5 w-36 animate-pulse rounded-sm bg-sunken/75"></span>
        </div>
      </div>
      <div class="flex shrink-0 items-center gap-1.5 max-md:hidden">
        <span class="block h-8 w-16 animate-pulse rounded-full bg-sunken/80"></span>
        <span class="block h-8 w-14 animate-pulse rounded-full bg-sunken/70"></span>
        <span class="block h-8 w-14 animate-pulse rounded-full bg-sunken/70"></span>
        <span class="block size-8 animate-pulse rounded-full bg-sunken/60"></span>
      </div>
      <div class="hidden shrink-0 items-center gap-1.5 max-md:flex">
        <span class="block h-7 w-14 animate-pulse rounded-full bg-sunken/80"></span>
        <span class="block size-7 animate-pulse rounded-full bg-sunken/60"></span>
      </div>
    </div>
  </header>
{:else}
  <header class="mb-2.5 overflow-hidden rounded-xl border border-line bg-panel max-md:mb-0 max-md:rounded-none max-md:border-x-0 max-md:border-t-0">
    <!-- 桌面端单行紧凑贴吧头（高信噪比，释放首屏帖子列表空间） -->
    <div class="h-8 bg-gradient-to-r from-accent-soft/90 via-accent-soft/40 to-transparent max-md:hidden" aria-hidden="true"></div>
    <div class="hidden flex-wrap items-center gap-x-3 gap-y-2 px-4 pt-2 pb-2.5 md:flex">
      <div class="flex min-w-0 flex-1 items-center gap-3">
        <div class="-mt-5 shrink-0 rounded-xl bg-panel p-0.5 shadow-sm">
          <Avatar src={displayAvatar} name={displayFname} seed={String(fid)} size={52} square />
        </div>
        <div class="min-w-0 flex-1">
          <div class="flex flex-wrap items-center gap-1.5">
            <h2 class="truncate text-[18px] leading-tight font-semibold tracking-tight text-ink">
              {forumTitle(displayFname)}
            </h2>
            {#if displayLevel > 0}
              <span class="lv-diamond {levelTier(displayLevel)} shrink-0" title="本吧等级 Lv.{displayLevel}">
                <span>{displayLevel}</span>
              </span>
            {/if}
            {#if managed && forum}
              <span class="inline-flex shrink-0 items-center gap-1 rounded-full bg-ok-soft px-2 py-0.5 text-[11px] font-medium text-ok-text">
                <ShieldCheck size={11} />{bawuRole[forum.bawu_role]}
              </span>
            {/if}
          </div>
          {#if forumMetaParts.length > 0}
            <p class="mt-0.5 min-h-4 truncate text-[12px] text-ink-3 tabular-nums">
              {forumMetaParts.join(' · ')}
            </p>
          {:else if !forum && data.forums.loading}
            <span class="mt-1 block h-3.5 w-32 animate-pulse rounded-sm bg-sunken/75" aria-hidden="true"></span>
          {/if}
          {#if userLevel && userLevel.levelup_score > 0}
            <div class="mt-1 flex max-w-[220px] items-center gap-2" data-testid="forum-level-progress">
              <div class="h-1.5 flex-1 overflow-hidden rounded-full exp-track">
                <div
                  class="h-full rounded-full bg-accent transition-all"
                  style="width: {Math.min(100, Math.round((userLevel.cur_score / userLevel.levelup_score) * 100))}%"
                ></div>
              </div>
              <span class="shrink-0 text-[10px] text-ink-3 tabular-nums">
                {userLevel.cur_score}/{userLevel.levelup_score}
              </span>
            </div>
          {/if}
        </div>
      </div>

      <div class="flex shrink-0 items-center gap-1.5">
        <button
          type="button"
          class="inline-flex h-8 shrink-0 items-center gap-1 rounded-full border border-line bg-panel px-3 text-xs font-medium whitespace-nowrap text-ink-2 transition-colors hover:bg-hover hover:text-ink"
          data-testid="forum-new-thread-btn"
          onclick={onOpenNewThread}
        >
          <MessageSquarePlus size={13} />发帖
        </button>
        <button
          type="button"
          class="inline-flex h-8 shrink-0 items-center gap-1 rounded-full px-3 text-xs font-medium whitespace-nowrap transition-colors disabled:opacity-60 {isFollowed
            ? 'border border-line bg-sunken/60 text-ink-2 hover:bg-hover hover:text-ink'
            : 'border border-accent/35 bg-accent-soft text-accent-text hover:opacity-90'}"
          aria-pressed={isFollowed}
          aria-busy={followLoading}
          data-testid="forum-follow-btn"
          onclick={onToggleFollow}
        >
          {#if isFollowed}
            <Check size={13} />已关注
          {:else}
            <Plus size={13} />关注
          {/if}
        </button>
        <button
          type="button"
          class="inline-flex h-8 shrink-0 items-center gap-1 rounded-full px-3.5 text-xs font-medium whitespace-nowrap transition-colors {signedToday
            ? 'bg-ok-soft text-ok-text'
            : 'bg-accent text-white shadow-xs hover:opacity-92'}"
          disabled={signedToday}
          aria-busy={signLoading}
          data-testid="forum-sign-btn"
          onclick={onSignIn}
        >
          {#if signedToday}
            <Check size={13} />已签
          {:else}
            签到
          {/if}
        </button>
        {@render moderationButton()}
        <button
          type="button"
          class="btn btn-quiet btn-icon size-8 rounded-full"
          aria-label="更多操作"
          title="更多操作"
          onclick={openMoreMenu}
        >
          <Ellipsis size={17} />
        </button>
      </div>
    </div>

    <!-- 移动端可折叠 Hero 吧头（紧凑高度，最大化首屏阅读空间） -->
    <div class="flex items-center gap-2.5 px-3.5 pt-1 pb-2.5 md:hidden" data-testid="forum-hero-mobile">
      <div class="shrink-0 overflow-hidden rounded-xl ring-1 ring-line/50 shadow-xs">
        <Avatar src={displayAvatar} name={displayFname} seed={String(fid)} size={40} square />
      </div>
      <div class="min-w-0 flex-1">
        <div class="flex items-center gap-1.5">
          <h2 class="truncate text-[16px] leading-tight font-semibold tracking-tight text-ink">
            {forumTitle(displayFname)}
          </h2>
          {#if managed && forum}
            <span class="inline-flex shrink-0 items-center gap-0.5 rounded-full bg-ok-soft px-1.5 py-0.5 text-[10px] font-medium text-ok-text">
              <ShieldCheck size={10} />{bawuRole[forum.bawu_role]}
            </span>
          {/if}
        </div>
        {#if forumMetaParts.length > 0 || displayLevel > 0}
          <div class="mt-0.5 flex min-h-4 items-center gap-1.5 text-[11px] text-ink-3 tabular-nums">
            {#if displayLevel > 0}
              <span class="lv-diamond {levelTier(displayLevel)} scale-90 shrink-0" title="本吧等级 Lv.{displayLevel}">
                <span>{displayLevel}</span>
              </span>
            {/if}
            {#if forumMetaParts.length > 0}
              <span class="truncate">{forumMetaParts.join(' · ')}</span>
            {/if}
          </div>
        {:else}
          <span class="mt-1 block h-3 w-28 animate-pulse rounded-sm bg-sunken/75" aria-hidden="true"></span>
        {/if}
      </div>

      <div class="flex shrink-0 items-center gap-1">
        {#if !isFollowed && (data.forums.loaded || localFollowed === false)}
          <button
            type="button"
            class="inline-flex h-7 shrink-0 items-center gap-0.5 rounded-full border border-line bg-panel px-2.5 text-[11.5px] font-medium whitespace-nowrap text-ink-2 transition-colors hover:bg-hover hover:text-ink disabled:opacity-60 max-md:min-h-9 pointer-coarse:min-h-9"
            aria-pressed={false}
            aria-busy={followLoading}
            data-testid="forum-follow-btn-mobile"
            onclick={onToggleFollow}
          >
            <Plus size={12} />关注
          </button>
        {/if}
        <button
          type="button"
          class="inline-flex h-7 shrink-0 items-center gap-1 rounded-full px-3 text-[11.5px] font-medium whitespace-nowrap transition-colors max-md:min-h-9 pointer-coarse:min-h-9 {signedToday
            ? 'bg-ok-soft text-ok-text'
            : 'bg-accent text-white shadow-xs hover:opacity-92'}"
          disabled={signedToday}
          aria-busy={signLoading}
          data-testid="forum-sign-btn-mobile"
          onclick={onSignIn}
        >
          {#if signedToday}
            <Check size={12} />已签
          {:else}
            签到
          {/if}
        </button>
        {@render moderationButton()}
        <button
          type="button"
          class="btn btn-quiet btn-icon size-7 rounded-full max-md:min-h-9 max-md:min-w-9 pointer-coarse:min-h-9 pointer-coarse:min-w-9"
          aria-label="更多操作"
          onclick={openMoreMenu}
        >
          <Ellipsis size={17} />
        </button>
      </div>
    </div>
  </header>
{/if}
