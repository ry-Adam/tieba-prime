<script lang="ts">
  import ChevronRight from 'lucide-svelte/icons/chevron-right';
  import EyeOff from 'lucide-svelte/icons/eye-off';
  import type { PagedList } from '$lib/stores/paged.svelte';
  import type { UserSearchItem } from '$lib/types';
  import { uniqueKey } from '$lib/utils/dedupe';
  import { forumTitle } from '$lib/utils/format';
  import Avatar from '../ui/Avatar.svelte';
  import Badge from '../ui/Badge.svelte';
  import State from '../ui/State.svelte';
  import { plainPortrait, userItemKey, type FollowedForum } from './profile-helpers';

  let {
    mode,
    isSelf,
    accountPortrait,
    accountUserId,
    hidesForums,
    hiddenForumTotal,
    ownForumsMissing,
    followedForums,
    forumsLoading,
    dossierError,
    peopleList,
    peopleEmptyText,
    followState,
    followBusy,
    onLoadForums,
    onOpenForum,
    onOpenUser,
    onToggleFollow,
    onGoAnalysis,
  }: {
    mode: 'forums' | 'follows' | 'fans';
    isSelf: boolean;
    accountPortrait: string;
    accountUserId: number;
    hidesForums: boolean;
    hiddenForumTotal: number;
    ownForumsMissing: boolean;
    followedForums: FollowedForum[];
    forumsLoading: boolean;
    dossierError: string | null;
    peopleList?: PagedList<UserSearchItem>;
    peopleEmptyText?: string;
    followState: Record<string, boolean>;
    followBusy: Record<string, boolean>;
    onLoadForums: (force?: boolean) => void;
    onOpenForum: (forum: FollowedForum) => void;
    onOpenUser: (user: UserSearchItem) => void;
    onToggleFollow: (portraitOrUid: string, follow: boolean) => void;
    onGoAnalysis: () => void;
  } = $props();
</script>

{#if mode === 'forums'}
  {#if hidesForums}
    <div class="flex flex-col items-center px-6 pt-8 pb-5 text-center">
      <EyeOff size={28} class="text-ink-3" />
      <p class="mt-3 text-sm font-medium text-ink">对方隐藏了关注的吧</p>
      {#if hiddenForumTotal > 0}
        <p class="mt-1 text-xs text-ink-3">主页显示共关注 {hiddenForumTotal} 个吧</p>
      {/if}
      <button type="button" class="btn mt-4 rounded-full" onclick={onGoAnalysis}>去分析里排查</button>
    </div>
  {/if}
  {#if ownForumsMissing}
    <State compact title="关注的吧加载失败" retry={() => onLoadForums(true)} />
  {/if}
  {#if followedForums.length}
    <ul class="divide-y divide-line">
      {#each followedForums as f, __i (uniqueKey(f.fname, __i))}
        <li>
          <button type="button" class="flex w-full items-center gap-3 px-4 py-2.5 text-left transition-colors hover:bg-hover" onclick={() => onOpenForum(f)}>
            <Avatar src={f.avatar} name={f.fname} size={40} square />
            <span class="min-w-0 flex-1 truncate text-sm font-medium text-ink">{forumTitle(f.fname)}</span>
            {#if f.level > 0}<Badge tone={f.level >= 10 ? 'warn' : f.level >= 4 ? 'info' : 'success'}>Lv.{f.level}</Badge>{/if}
            <ChevronRight size={16} class="shrink-0 text-ink-3" />
          </button>
        </li>
      {/each}
    </ul>
  {:else if !isSelf && dossierError}
    <State compact title="关注的吧加载失败" text={dossierError} retry={() => onLoadForums()} />
  {:else if forumsLoading}
    <div class="divide-y divide-line" aria-busy="true" aria-label="正在加载" data-testid="profile-forums-skeleton">
      {#each [0, 1, 2, 3] as i (i)}
        <div class="flex items-center gap-3 px-4 py-2.5">
          <span class="block size-10 shrink-0 animate-pulse rounded-lg bg-sunken"></span>
          <span class="block h-4 animate-pulse rounded-sm bg-sunken {i % 2 === 0 ? 'w-28' : 'w-20'}"></span>
        </div>
      {/each}
    </div>
  {:else if !hidesForums && !ownForumsMissing}
    <State compact text="暂无关注的吧" />
  {/if}
{:else if peopleList}
  {#if peopleList.rows.length}
    <ul class="divide-y divide-line">
      {#each peopleList.rows as u, __i (uniqueKey(userItemKey(u), __i))}
        {const key = $derived(plainPortrait(u.portrait) || (u.user_id > 0 ? String(u.user_id) : ''))}
        {const mine = $derived((accountPortrait && plainPortrait(u.portrait) === plainPortrait(accountPortrait)) || (accountUserId > 0 && u.user_id === accountUserId))}
        {const followed = $derived(followState[key] ?? u.is_followed ?? false)}
        <li class="flex items-center gap-3 px-4 py-3">
          <button type="button" class="flex min-w-0 flex-1 items-center gap-3 text-left" onclick={() => onOpenUser(u)}>
            <Avatar src={u.avatar_url} name={u.nick_name || u.user_name} size={40} />
            <span class="min-w-0 flex-1">
              <span class="block truncate text-sm font-medium text-ink">{u.nick_name || u.user_name}</span>
              {#if u.intro}<span class="block truncate text-xs text-ink-3">{u.intro}</span>{/if}
            </span>
          </button>
          {#if !mine && key}
            <button
              type="button"
              class="btn shrink-0 rounded-full {followed ? '' : 'btn-primary'}"
              disabled={followBusy[key]}
              onclick={() => onToggleFollow(key, !followed)}>{followed ? '已关注' : '关注'}</button
            >
          {/if}
        </li>
      {/each}
    </ul>
  {:else if peopleList.loading}
    <div class="divide-y divide-line" aria-busy="true" aria-label="正在加载" data-testid="profile-people-skeleton">
      {#each [0, 1, 2, 3, 4] as i (i)}
        <div class="flex items-center gap-3 px-4 py-3">
          <span class="block size-10 shrink-0 animate-pulse rounded-full bg-sunken"></span>
          <div class="min-w-0 flex-1 space-y-1.5">
            <span class="block h-4 animate-pulse rounded-sm bg-sunken {i % 2 === 0 ? 'w-24' : 'w-28'}"></span>
            <span class="block h-3 w-36 animate-pulse rounded-sm bg-sunken/70"></span>
          </div>
          <span class="block h-8 w-16 shrink-0 animate-pulse rounded-lg bg-sunken/80"></span>
        </div>
      {/each}
    </div>
  {:else if peopleList.error}
    <State compact title="加载失败" text={peopleList.error} retry={() => peopleList.reload()} />
  {:else if peopleList.loaded}
    <State compact text={peopleEmptyText ?? '暂无数据'} />
  {/if}
  {#if peopleList.rows.length && (!peopleList.ended || peopleList.error)}
    <div class="flex flex-col items-center gap-2 py-5">
      {#if peopleList.error}<p class="text-sm text-danger-text" role="alert">{peopleList.error}</p>{/if}
      <button type="button" class="btn" disabled={peopleList.loading} onclick={() => peopleList.more()}>
        {peopleList.loading ? '正在加载…' : peopleList.error ? '重试' : '加载更多'}
      </button>
    </div>
  {/if}
{/if}
