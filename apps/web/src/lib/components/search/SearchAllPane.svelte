<script lang="ts">
  import ChevronRight from 'lucide-svelte/icons/chevron-right';
  import Compass from 'lucide-svelte/icons/compass';
  import MessageSquare from 'lucide-svelte/icons/message-square';
  import Search from 'lucide-svelte/icons/search';
  import UserRound from 'lucide-svelte/icons/user-round';
  import State from '$lib/components/ui/State.svelte';
  import type { ForumSearchItem, UserSearchItem } from '$lib/types';
  import SearchThreadsPane from './SearchThreadsPane.svelte';
  import SearchUsersForumsPane from './SearchUsersForumsPane.svelte';
  import type { SearchPostRow, SearchTab } from './search-helpers';

  interface Props {
    activeQuery: string;
    scope: { fid?: number; fname: string } | null;
    allLoading: boolean;
    allEmpty: boolean;
    forumItems: ForumSearchItem[];
    forumsLoading: boolean;
    postItems: SearchPostRow[];
    postsLoading: boolean;
    sortedUsers: UserSearchItem[];
    usersLoading: boolean;
    followingMap: Record<number, boolean>;
    onClearScope: () => void;
    onSelectTab: (tab: SearchTab) => void;
    onOpenForum: (item: ForumSearchItem) => void;
    onToggleFollow: (e: MouseEvent, item: ForumSearchItem) => void;
    onOpenPost: (item: SearchPostRow) => void;
    onOpenUser: (user: UserSearchItem) => void;
  }

  let {
    activeQuery,
    scope,
    allLoading,
    allEmpty,
    forumItems,
    forumsLoading,
    postItems,
    postsLoading,
    sortedUsers,
    usersLoading,
    followingMap,
    onClearScope,
    onSelectTab,
    onOpenForum,
    onToggleFollow,
    onOpenPost,
    onOpenUser,
  }: Props = $props();
</script>

<div class="mt-4 space-y-5">
  {#if allLoading && forumItems.length === 0 && postItems.length === 0 && sortedUsers.length === 0}
    <div class="space-y-4" aria-busy="true" aria-label="正在搜索" data-testid="search-all-skeleton">
      <div class="grid grid-cols-2 gap-2.5 max-sm:grid-cols-1">
        {#each { length: 2 } as _, i (i)}
          <div class="flex items-center gap-3 rounded-xl border border-line bg-panel px-3.5 py-3">
            <span class="block size-11 shrink-0 animate-pulse rounded-xl bg-sunken"></span>
            <div class="min-w-0 flex-1 space-y-1.5">
              <span class="block h-4 w-24 animate-pulse rounded-sm bg-sunken"></span>
              <span class="block h-3 w-32 animate-pulse rounded-sm bg-sunken/75"></span>
            </div>
            <span class="block h-7 w-14 shrink-0 animate-pulse rounded-full bg-sunken/80"></span>
          </div>
        {/each}
      </div>
      <div class="divide-y divide-line overflow-hidden rounded-xl border border-line bg-panel max-md:rounded-none max-md:border-x-0">
        {#each { length: 4 } as _, i (i)}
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
    </div>
  {:else if allEmpty}
    <State icon={Search} title="暂无相关内容">
      {#if scope}
        <button type="button" class="btn" onclick={onClearScope}>切回全站搜索</button>
      {/if}
    </State>
  {:else}
    <!-- 相关吧 -->
    {#if forumsLoading && forumItems.length === 0}
      <section>
        <div class="mb-2 h-4 w-16 animate-pulse rounded-sm bg-sunken"></div>
        <div class="grid grid-cols-2 gap-2.5 max-sm:grid-cols-1">
          {#each { length: 2 } as _, i (i)}
            <div class="flex items-center gap-3 rounded-xl border border-line bg-panel px-3.5 py-3">
              <span class="block size-11 shrink-0 animate-pulse rounded-xl bg-sunken"></span>
              <div class="min-w-0 flex-1 space-y-1.5">
                <span class="block h-4 w-24 animate-pulse rounded-sm bg-sunken"></span>
                <span class="block h-3 w-32 animate-pulse rounded-sm bg-sunken/75"></span>
              </div>
              <span class="block h-7 w-14 shrink-0 animate-pulse rounded-full bg-sunken/80"></span>
            </div>
          {/each}
        </div>
      </section>
    {:else if forumItems.length > 0}
      <section>
        <div class="mb-2.5 flex flex-wrap items-center justify-between gap-2">
          <h2 class="flex items-center gap-1.5 text-[14px] font-semibold text-ink">
            <Compass size={15} class="text-accent-text" />
            <span>相关吧</span>
          </h2>
          <button
            type="button"
            class="inline-flex items-center gap-0.5 text-xs text-ink-3 transition-colors hover:text-accent-text max-md:min-h-9 pointer-coarse:min-h-9"
            onclick={() => onSelectTab('forums')}
          >
            <span>查看更多</span>
            <ChevronRight size={14} />
          </button>
        </div>
        <SearchUsersForumsPane
          mode="forums"
          compact
          {activeQuery}
          forums={forumItems}
          {followingMap}
          {onOpenForum}
          {onToggleFollow}
        />
      </section>
    {/if}

    <!-- 相关贴 -->
    {#if postsLoading && postItems.length === 0}
      <section>
        <div class="mb-2 h-4 w-16 animate-pulse rounded-sm bg-sunken"></div>
        <div class="divide-y divide-line overflow-hidden rounded-xl border border-line bg-panel max-md:rounded-none max-md:border-x-0">
          {#each { length: 3 } as _, i (i)}
            <div class="space-y-2 px-4 py-3.5">
              <div class="flex items-center gap-2">
                <span class="block h-4 animate-pulse rounded-sm bg-sunken {i % 2 === 0 ? 'w-2/3' : 'w-3/5'}"></span>
                <span class="ml-auto block h-5 w-14 shrink-0 animate-pulse rounded-full bg-sunken/75"></span>
              </div>
              <span class="block h-3.5 w-full animate-pulse rounded-sm bg-sunken/75"></span>
              <span class="block h-3.5 w-3/4 animate-pulse rounded-sm bg-sunken/65"></span>
              <div class="flex items-center gap-2 pt-0.5">
                <span class="block h-3 w-16 animate-pulse rounded-sm bg-sunken/70"></span>
                <span class="block h-3 w-10 animate-pulse rounded-sm bg-sunken/65"></span>
                <span class="ml-auto block h-3 w-10 animate-pulse rounded-sm bg-sunken/65"></span>
              </div>
            </div>
          {/each}
        </div>
      </section>
    {:else if postItems.length > 0}
      <section>
        <div class="mb-2.5 flex flex-wrap items-center justify-between gap-2">
          <h2 class="flex items-center gap-1.5 text-[14px] font-semibold text-ink">
            <MessageSquare size={15} class="text-accent-text" />
            <span>相关贴</span>
          </h2>
          <button
            type="button"
            class="inline-flex items-center gap-0.5 text-xs text-ink-3 transition-colors hover:text-accent-text max-md:min-h-9 pointer-coarse:min-h-9"
            onclick={() => onSelectTab('posts')}
          >
            <span>查看更多</span>
            <ChevronRight size={14} />
          </button>
        </div>
        <SearchThreadsPane compact items={postItems} {onOpenPost} />
      </section>
    {/if}

    <!-- 相关用户 -->
    {#if usersLoading && sortedUsers.length === 0}
      <section>
        <div class="mb-2 h-4 w-20 animate-pulse rounded-sm bg-sunken"></div>
        <div class="divide-y divide-line overflow-hidden rounded-xl border border-line bg-panel max-md:rounded-none max-md:border-x-0">
          {#each { length: 2 } as _, i (i)}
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
      </section>
    {:else if sortedUsers.length > 0}
      <section>
        <div class="mb-2.5 flex flex-wrap items-center justify-between gap-2">
          <h2 class="flex items-center gap-1.5 text-[14px] font-semibold text-ink">
            <UserRound size={15} class="text-accent-text" />
            <span>相关用户</span>
          </h2>
          <button
            type="button"
            class="inline-flex items-center gap-0.5 text-xs text-ink-3 transition-colors hover:text-accent-text max-md:min-h-9 pointer-coarse:min-h-9"
            onclick={() => onSelectTab('users')}
          >
            <span>查看更多</span>
            <ChevronRight size={14} />
          </button>
        </div>
        <SearchUsersForumsPane mode="users" compact {activeQuery} users={sortedUsers} {onOpenUser} />
      </section>
    {/if}
  {/if}
</div>
