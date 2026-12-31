<script lang="ts">
  import { noticeImageProxyUrl } from '$lib/utils/links';
  import AlertTriangle from 'lucide-svelte/icons/alert-triangle';
  import ChevronDown from 'lucide-svelte/icons/chevron-down';
  import ChevronRight from 'lucide-svelte/icons/chevron-right';
  import { openWebUrl } from '$lib/actions';
  import { data } from '$lib/stores/data.svelte';
  import type { ForumAppealReminder } from '$lib/types';
  import { uniqueKey } from '$lib/utils/dedupe';
  import { forumTitle } from '$lib/utils/format';
  import { noticeTime, type Notice } from './messages-helpers.svelte';

  export interface NoticeAction {
    label: string;
    run: () => void;
    fallbackUrl?: string;
  }

  interface Props {
    list: Notice[];
    showExtraReminders: boolean;
    extraReminders: ForumAppealReminder[];
    noticeAction: (n: Notice) => NoticeAction | null;
    onOpenReminder: (item: ForumAppealReminder) => void;
  }

  let {
    list,
    showExtraReminders,
    extraReminders,
    noticeAction,
    onOpenReminder,
  }: Props = $props();

  let expandedNotices = $state<Record<string, boolean>>({});
  let failedCovers = $state<Record<string, boolean>>({});
  let loadedCovers = $state<Record<string, boolean>>({});

  function toggleNotice(id: string) {
    expandedNotices = { ...expandedNotices, [id]: !expandedNotices[id] };
  }
</script>

{#if list.length > 0}
  <div class="space-y-3 p-4 max-md:p-3">
    {#each list as n, i (uniqueKey(n.id, i))}
      {const when = $derived(noticeTime(n.created_at))}
      {const action = $derived(noticeAction(n))}
      {const open = $derived(Boolean(expandedNotices[n.id]))}
      {const hasCover = $derived(Boolean(n.cover_url && !failedCovers[n.id]))}
      <article
        class="overflow-hidden rounded-xl border border-line bg-panel transition-colors hover:border-line-strong"
        data-testid="msg-notice-card"
      >
        <div class="px-4 pt-3.5">
          <h3 class="flex items-start justify-between gap-2 text-[14.5px] leading-snug font-semibold break-words text-ink">
            <span class="min-w-0 flex-1">{n.title}</span>
            {#if when}
              <span class="shrink-0 pt-0.5 text-[11px] font-normal whitespace-nowrap text-ink-3 tabular-nums">{when}</span>
            {/if}
          </h3>
        </div>
        {#if hasCover}
          <div class="relative mx-4 mt-2.5 aspect-[16/7] max-h-[220px] w-[calc(100%-2rem)] max-w-[560px] overflow-hidden rounded-lg bg-sunken">
            {#if !loadedCovers[n.id]}
              <div class="absolute inset-0 animate-pulse bg-sunken"></div>
            {/if}
            <img
              src={noticeImageProxyUrl(n.cover_url)}
              alt=""
              loading="lazy"
              decoding="async"
              referrerpolicy="no-referrer"
              class="h-full w-full object-cover transition-opacity duration-200 {loadedCovers[n.id] ? 'opacity-100' : 'opacity-0'}"
              onload={(e) => {
                const img = e.currentTarget as HTMLImageElement;
                if (img.naturalWidth > 0) {
                  loadedCovers = { ...loadedCovers, [n.id]: true };
                } else {
                  failedCovers = { ...failedCovers, [n.id]: true };
                }
              }}
              onerror={() => (failedCovers = { ...failedCovers, [n.id]: true })}
            />
          </div>
        {/if}
        <div class="px-4 pt-2.5 pb-3.5">
          {#if n.content}
            <p class="whitespace-pre-line text-[13px] leading-relaxed break-words text-ink-2 {open ? '' : 'line-clamp-3'}">
              {n.content}
            </p>
            {#if n.content.length > 96 || n.content.includes('\n')}
              <button
                type="button"
                class="mt-1 inline-flex items-center gap-0.5 text-[12px] text-ink-3 hover:text-ink-2 max-md:min-h-9 pointer-coarse:min-h-9"
                onclick={() => toggleNotice(n.id)}
              >
                {open ? '收起' : '展开'}
                <ChevronDown size={13} class="transition-transform {open ? 'rotate-180' : ''}" />
              </button>
            {/if}
          {/if}
          {#if action || n.forum_name}
            <div class="mt-3 flex flex-wrap items-center justify-between gap-2 border-t border-line/60 pt-2.5">
              <div class="flex min-w-0 flex-wrap items-center gap-x-3 gap-y-1">
                {#if n.forum_name}
                  <span class="truncate text-[12px] text-ink-3">{forumTitle(n.forum_name)}</span>
                {/if}
                {#if action?.fallbackUrl}
                  <button
                    type="button"
                    class="inline-flex items-center text-[11.5px] text-ink-3 hover:text-ink-2 hover:underline max-md:min-h-9 pointer-coarse:min-h-9"
                    onclick={() => openWebUrl(action.fallbackUrl!, data.defaultAccount?.id, n.title || '官方详情')}
                  >
                    打开官方原页
                  </button>
                {/if}
              </div>
              {#if action}
                <button
                  type="button"
                  class="inline-flex shrink-0 items-center gap-0.5 text-[13px] font-medium text-accent-text hover:underline max-md:min-h-9 pointer-coarse:min-h-9"
                  onclick={action.run}
                >
                  {action.label}
                  <ChevronRight size={15} />
                </button>
              {/if}
            </div>
          {/if}
        </div>
      </article>
    {/each}
  </div>
{/if}

{#if showExtraReminders && extraReminders.length > 0}
  <section class="border-t border-line px-4 py-3.5" data-testid="msg-bazhu-reminders">
    <h3 class="mb-2 flex items-center gap-1.5 text-[12px] font-medium text-ink-3">
      <AlertTriangle size={13} />本吧待处理提醒
    </h3>
    <ul class="space-y-1.5">
      {#each extraReminders as item (item.fid)}
        <li>
          <button
            type="button"
            class="flex w-full items-center justify-between gap-2 rounded-lg bg-sunken/70 px-3 py-2 text-left text-[13px] text-ink transition-colors hover:bg-hover"
            onclick={() => onOpenReminder(item)}
          >
            <span class="truncate font-medium">{forumTitle(item.forum_name)}</span>
            <span class="shrink-0 text-[12px] text-accent-text tabular-nums">
              {`申诉 ${item.pending_appeals ?? 0} 条`}
            </span>
          </button>
        </li>
      {/each}
    </ul>
  </section>
{/if}
