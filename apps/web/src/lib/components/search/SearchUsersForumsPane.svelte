<script lang="ts">
  import ChevronRight from 'lucide-svelte/icons/chevron-right';
  import Compass from 'lucide-svelte/icons/compass';
  import UserRound from 'lucide-svelte/icons/user-round';
  import { openForumByName } from '$lib/actions';
  import Avatar from '$lib/components/ui/Avatar.svelte';
  import Badge from '$lib/components/ui/Badge.svelte';
  import State from '$lib/components/ui/State.svelte';
  import type { ForumSearchItem, UserSearchItem } from '$lib/types';
  import { uniqueKey } from '$lib/utils/dedupe';
  import { cleanRealUserName, countText, forumTitle, hasInvisibleNickname } from '$lib/utils/format';
  import { formatTbAge, highlightParts, userMatchBadge, userTitle } from './search-helpers';

  interface Props {
    mode: 'forums' | 'users';
    compact?: boolean;
    activeQuery: string;
    forums?: ForumSearchItem[];
    users?: UserSearchItem[];
    followingMap?: Record<number, boolean>;
    hasExactForum?: boolean;
    normalizedTargetForum?: string;
    loading?: boolean;
    error?: string | null;
    onOpenForum?: (item: ForumSearchItem) => void;
    onToggleFollow?: (e: MouseEvent, item: ForumSearchItem) => void;
    onOpenUser?: (user: UserSearchItem) => void;
    onRetry?: () => void;
  }

  let {
    mode,
    compact = false,
    activeQuery,
    forums = [],
    users = [],
    followingMap = {},
    hasExactForum = true,
    normalizedTargetForum = '',
    loading = false,
    error = null,
    onOpenForum,
    onToggleFollow,
    onOpenUser,
    onRetry,
  }: Props = $props();
</script>

{#if mode === 'forums'}
  {#if compact}
    <div class="grid grid-cols-2 gap-2.5 max-sm:grid-cols-1">
      {#each forums.slice(0, 4) as item, __i (uniqueKey(item.fid, __i))}
        <div
          role="button"
          tabindex="0"
          class="flex cursor-pointer items-center gap-3 rounded-xl border border-line bg-panel p-3 transition-colors hover:border-line-strong hover:bg-hover/60"
          onclick={() => onOpenForum?.(item)}
          onkeydown={(e) => {
            if (e.key === 'Enter' || e.key === ' ') {
              e.preventDefault();
              onOpenForum?.(item);
            }
          }}
        >
          <Avatar src={item.avatar_url} name={item.fname} seed={String(item.fid)} size={44} square />
          <div class="min-w-0 flex-1">
            <p class="truncate text-[14px] font-medium text-ink">
              {#each highlightParts(forumTitle(item.fname), activeQuery) as seg, i (i)}{#if seg.hit}<span class="font-semibold text-accent-text">{seg.text}</span>{:else}{seg.text}{/if}{/each}
            </p>
            <p class="mt-0.5 truncate text-[12px] text-ink-3 tabular-nums">
              关注 {countText(item.member_num)} · 贴子 {countText(item.post_num)}
            </p>
          </div>
          <button
            type="button"
            disabled={Boolean(followingMap[item.fid])}
            class="shrink-0 rounded-full px-3 py-1 text-xs font-medium whitespace-nowrap transition-colors disabled:opacity-60 max-md:min-h-9 pointer-coarse:min-h-9 {item.is_followed
              ? 'border border-line bg-sunken text-ink-2 hover:text-ink'
              : 'bg-accent text-accent-ink hover:opacity-90'}"
            onclick={(e) => onToggleFollow?.(e, item)}
          >
            {item.is_followed ? '已关注' : '关注'}
          </button>
        </div>
      {/each}
    </div>
  {:else}
    <div class="mt-4">
      {#if loading && forums.length === 0}
        <div class="space-y-2.5" aria-busy="true" aria-label="正在搜索贴吧" data-testid="search-forums-skeleton">
          {#each { length: 5 } as _, i (i)}
            <div class="flex items-center gap-3.5 rounded-xl border border-line bg-panel px-4 py-3.5">
              <span class="block size-11 shrink-0 animate-pulse rounded-xl bg-sunken"></span>
              <div class="min-w-0 flex-1 space-y-1.5">
                <span class="block h-4 w-28 animate-pulse rounded-sm bg-sunken"></span>
                <span class="block h-3 w-40 animate-pulse rounded-sm bg-sunken/75"></span>
              </div>
              <span class="block h-8 w-16 shrink-0 animate-pulse rounded-full bg-sunken/80"></span>
            </div>
          {/each}
        </div>
      {:else if error && forums.length === 0}
        <State title="贴吧搜索失败" text={error} retry={onRetry} />
      {:else if forums.length === 0}
        <State icon={Compass} title="暂无相关贴吧">
          {#if normalizedTargetForum}
            <button type="button" class="btn" onclick={() => openForumByName(normalizedTargetForum)}>
              尝试进入「{forumTitle(normalizedTargetForum)}」
            </button>
          {/if}
        </State>
      {:else}
        <ul class="divide-y divide-line overflow-hidden rounded-xl border border-line bg-panel max-md:rounded-none max-md:border-x-0">
          {#each forums as item, __i (uniqueKey(item.fid, __i))}
            <li>
              <div
                role="button"
                tabindex="0"
                class="flex cursor-pointer items-center gap-3.5 px-4 py-3.5 transition-colors hover:bg-hover"
                onclick={() => onOpenForum?.(item)}
                onkeydown={(e) => {
                  if (e.key === 'Enter' || e.key === ' ') {
                    e.preventDefault();
                    onOpenForum?.(item);
                  }
                }}
              >
                <Avatar src={item.avatar_url} name={item.fname} seed={String(item.fid)} size={48} square />
                <div class="min-w-0 flex-1">
                  <p class="truncate text-[15px] font-medium text-ink">
                    {#each highlightParts(forumTitle(item.fname), activeQuery) as seg, i (i)}{#if seg.hit}<span class="font-semibold text-accent-text">{seg.text}</span>{:else}{seg.text}{/if}{/each}
                  </p>
                  <p class="mt-0.5 text-[12px] text-ink-3 tabular-nums">
                    关注 {countText(item.member_num)} · 贴子 {countText(item.post_num)}
                  </p>
                  {#if item.slogan}
                    <p class="mt-1 line-clamp-1 text-[12.5px] text-ink-2">{item.slogan}</p>
                  {/if}
                </div>
                <button
                  type="button"
                  disabled={Boolean(followingMap[item.fid])}
                  class="shrink-0 rounded-full px-3.5 py-1.5 text-xs font-medium whitespace-nowrap transition-colors disabled:opacity-60 max-md:min-h-9 pointer-coarse:min-h-9 {item.is_followed
                    ? 'border border-line bg-sunken text-ink-2 hover:text-ink'
                    : 'bg-accent text-accent-ink hover:opacity-90'}"
                  onclick={(e) => onToggleFollow?.(e, item)}
                >
                  {item.is_followed ? '已关注' : '关注'}
                </button>
              </div>
            </li>
          {/each}
        </ul>

        {#if !hasExactForum && normalizedTargetForum}
          <div class="mt-4 flex flex-wrap items-center justify-center gap-2 text-xs text-ink-3">
            <span>暂无同名贴吧“{forumTitle(normalizedTargetForum)}”</span>
            <button
              type="button"
              class="font-medium text-accent-text hover:underline"
              onclick={() => openForumByName(normalizedTargetForum)}
            >
              尝试直接进吧
            </button>
          </div>
        {/if}
      {/if}
    </div>
  {/if}
{:else}
  {#snippet userRows(list: UserSearchItem[], isCompact: boolean)}
    <ul class="divide-y divide-line overflow-hidden rounded-xl border border-line bg-panel max-md:rounded-none max-md:border-x-0">
      {#each list as user, __i (uniqueKey(user.portrait || user.user_name, __i))}
        {const name = $derived(userTitle(user))}
        {const badge = $derived(userMatchBadge(user))}
        {const cleanUserName = $derived(cleanRealUserName(user.user_name))}
        {const showUserName = $derived(Boolean(cleanUserName) && cleanUserName !== name)}
        <li>
          <button
            type="button"
            class="flex w-full items-center text-left transition-colors hover:bg-hover {isCompact ? 'gap-3 px-4 py-3' : 'gap-3.5 px-4 py-3.5'}"
            onclick={() => onOpenUser?.(user)}
          >
            <Avatar
              src={user.avatar_url}
              name={name}
              seed={user.portrait || user.user_name}
              size={isCompact ? 42 : 44}
              priority={__i < 10}
            />
            <div class="min-w-0 flex-1">
              <div class="flex flex-wrap items-center gap-1.5">
                <span class="truncate font-medium text-ink {isCompact ? 'text-[14px]' : 'text-[15px]'}">
                  {#each highlightParts(name, activeQuery) as seg, i (i)}{#if seg.hit}<span class="font-semibold text-accent-text">{seg.text}</span>{:else}{seg.text}{/if}{/each}
                </span>
                {#if hasInvisibleNickname(user)}
                  <span class="inline-flex h-4 shrink-0 items-center rounded-full bg-warn-soft px-1.5 text-[10px] leading-none font-medium whitespace-nowrap text-warn-text">隐形昵称</span>
                {/if}
                {#if badge}
                  <Badge tone={badge.tone}>{badge.label}</Badge>
                {/if}
              </div>
              <div class="mt-0.5 flex flex-wrap items-center gap-y-0.5 text-[12px] text-ink-3 {isCompact ? 'gap-x-2' : 'gap-x-2.5'}">
                {#if showUserName}
                  <span class="truncate">
                    用户名：{#each highlightParts(cleanUserName, activeQuery) as seg, i (i)}{#if seg.hit}<span class="font-semibold text-accent-text">{seg.text}</span>{:else}{seg.text}{/if}{/each}
                  </span>
                {/if}
                {#if user.tieba_uid > 0}
                  <span class="tabular-nums">贴吧ID: {user.tieba_uid}</span>
                {/if}
                {#if user.fans_num > 0}
                  <span class="tabular-nums">粉丝 {countText(user.fans_num)}</span>
                {/if}
                {#if user.tb_age}
                  <span>{formatTbAge(user.tb_age)}</span>
                {/if}
                {#if isCompact && user.intro}
                  <span class="min-w-0 truncate text-ink-2">{user.intro}</span>
                {/if}
                {#if !isCompact && user.ip_location}
                  <span>IP属地 {user.ip_location}</span>
                {/if}
              </div>
              {#if !isCompact && user.intro}
                <p class="mt-1 line-clamp-1 text-[12.5px] text-ink-2">{user.intro}</p>
              {/if}
            </div>
            <ChevronRight size={isCompact ? 15 : 16} class="shrink-0 text-ink-3" />
          </button>
        </li>
      {/each}
    </ul>
  {/snippet}

  {#if compact}
    {@render userRows(users.slice(0, 4), true)}
  {:else}
    <div class="mt-4">
      {#if loading && users.length === 0}
        <div
          class="divide-y divide-line overflow-hidden rounded-xl border border-line bg-panel max-md:rounded-none max-md:border-x-0"
          aria-busy="true"
          aria-label="正在搜索用户"
          data-testid="search-users-skeleton"
        >
          {#each { length: 5 } as _, i (i)}
            <div class="flex items-center gap-3.5 px-4 py-3.5">
              <span class="block size-11 shrink-0 animate-pulse rounded-full bg-sunken"></span>
              <div class="min-w-0 flex-1 space-y-1.5">
                <div class="flex items-center gap-2">
                  <span class="block h-4 w-24 animate-pulse rounded-sm bg-sunken"></span>
                  <span class="block h-4 w-12 animate-pulse rounded-sm bg-sunken/75"></span>
                </div>
                <span class="block h-3 w-36 animate-pulse rounded-sm bg-sunken/70"></span>
              </div>
              <span class="block size-4 shrink-0 animate-pulse rounded-sm bg-sunken/60"></span>
            </div>
          {/each}
        </div>
      {:else if error && users.length === 0}
        <State title="用户搜索失败" text={error} retry={onRetry} />
      {:else if users.length === 0}
        <State icon={UserRound} title="暂无相关用户" />
      {:else}
        {@render userRows(users, false)}
      {/if}
    </div>
  {/if}
{/if}
