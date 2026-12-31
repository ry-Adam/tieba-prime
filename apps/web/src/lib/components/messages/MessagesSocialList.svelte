<script lang="ts">
  import Avatar from '$lib/components/ui/Avatar.svelte';
  import type { TiebaAgreeItem, UserSearchItem } from '$lib/types';
  import { uniqueKey } from '$lib/utils/dedupe';
  import { forumTitle, timeAgo } from '$lib/utils/format';
  import { agreeActionLabel } from './messages-helpers.svelte';

  interface Props {
    mode: 'agree' | 'fans';
    agrees?: TiebaAgreeItem[];
    fans?: UserSearchItem[];
    hasMore: boolean;
    loadingMore: boolean;
    onOpenProfile: (portrait: string, name: string, avatar?: string) => void;
    onOpenAgreeThread: (item: TiebaAgreeItem) => void;
    onOpenForum: (fid: number, fname: string) => void;
    onLoadMore: () => void;
  }

  let {
    mode,
    agrees = [],
    fans = [],
    hasMore,
    loadingMore,
    onOpenProfile,
    onOpenAgreeThread,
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

{#if mode === 'agree'}
  <ul class="divide-y divide-line">
    {#each agrees as item, i (uniqueKey(item.id, i))}
      <li class="px-4 py-3.5 transition-colors hover:bg-hover/40" data-testid="msg-item">
        <div class="flex items-start gap-3">
          <button
            type="button"
            class="shrink-0 rounded-full focus-visible:outline focus-visible:outline-accent"
            onclick={() => onOpenProfile(item.agreeer_portrait, item.agreeer_name, item.agreeer_avatar)}
            aria-label="查看 {item.agreeer_name} 的主页"
          >
            <Avatar src={item.agreeer_avatar} name={item.agreeer_name || '贴吧用户'} seed={item.agreeer_portrait || item.agreeer_name} size={38} />
          </button>
          <div class="min-w-0 flex-1">
            <div class="flex items-center justify-between gap-2">
              <div class="min-w-0 truncate text-[13.5px]">
                <button
                  type="button"
                  class="font-semibold text-ink hover:text-accent-text"
                  onclick={() => onOpenProfile(item.agreeer_portrait, item.agreeer_name, item.agreeer_avatar)}
                >
                  {item.agreeer_name || '贴吧用户'}
                </button>
                <span class="ml-1 text-[12.5px] text-ink-3">{agreeActionLabel(item)}</span>
              </div>
              {#if item.created_at > 0}
                <span class="shrink-0 text-[11px] text-ink-3 tabular-nums">{timeAgo(item.created_at)}</span>
              {/if}
            </div>
            {#if item.tid > 0}
              <button
                type="button"
                class="mt-2 flex w-full items-center gap-2 rounded-lg bg-sunken/70 px-2.5 py-2 text-left text-[12.5px] text-ink-2 transition-colors hover:bg-hover hover:text-ink"
                onclick={() => onOpenAgreeThread(item)}
              >
                <span class="min-w-0 flex-1 truncate">{item.title || '查看原帖'}</span>
                {#if item.fname}
                  <span class="shrink-0 text-[11px] text-ink-3">{forumTitle(item.fname)}</span>
                {/if}
              </button>
            {:else if item.fname}
              <div class="mt-2">{@render forumPill(item.fid, item.fname)}</div>
            {/if}
          </div>
        </div>
      </li>
    {/each}
  </ul>
{:else}
  <ul class="divide-y divide-line">
    {#each fans as fan, i (uniqueKey(fan.portrait || fan.user_name, i))}
      {const name = $derived(fan.nick_name || fan.user_name || '贴吧用户')}
      <li>
        <button
          type="button"
          class="flex w-full items-center gap-3 px-4 py-3 text-left transition-colors hover:bg-hover"
          data-testid="msg-item"
          onclick={() => onOpenProfile(fan.portrait, name, fan.avatar_url)}
        >
          <Avatar src={fan.avatar_url} {name} seed={fan.portrait || fan.user_name} size={40} priority={i < 10} />
          <div class="min-w-0 flex-1">
            <p class="truncate text-[14px] font-medium text-ink">{name}</p>
            {#if fan.intro}
              <p class="mt-0.5 truncate text-[12px] text-ink-3">{fan.intro}</p>
            {:else}
              <p class="mt-0.5 text-[12px] text-ink-3">关注了你</p>
            {/if}
          </div>
          <span class="shrink-0 text-[12px] text-ink-3">查看主页</span>
        </button>
      </li>
    {/each}
  </ul>
{/if}

{#if hasMore}
  <div class="flex justify-center py-4">
    <button type="button" class="btn h-8 px-4 text-xs max-md:min-h-9 pointer-coarse:min-h-9" disabled={loadingMore} onclick={onLoadMore}>
      {loadingMore ? '加载中…' : '加载更多'}
    </button>
  </div>
{/if}
