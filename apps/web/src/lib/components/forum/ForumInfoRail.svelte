<script lang="ts">
  import Globe from 'lucide-svelte/icons/globe';
  import Inbox from 'lucide-svelte/icons/inbox';
  import Repeat from 'lucide-svelte/icons/repeat';
  import ScanSearch from 'lucide-svelte/icons/scan-search';
  import ShieldCheck from 'lucide-svelte/icons/shield-check';
  import { openWebUrl, webUrl } from '$lib/actions';
  import { data } from '$lib/stores/data.svelte';
  import { workspace } from '$lib/stores/workspace.svelte';
  import type { Forum } from '$lib/types';
  import { forumTitle } from '$lib/utils/format';

  interface Props {
    forum: Forum | undefined;
    displayFname: string;
    managed: boolean;
    onSelectPatrol: () => void;
    onSelectKeywords: () => void;
    onOpenOriginal: (forum: Forum) => void;
  }

  let {
    forum,
    displayFname,
    managed,
    onSelectPatrol,
    onSelectKeywords,
    onOpenOriginal,
  }: Props = $props();
</script>

<aside class="hidden w-[256px] shrink-0 xl:block" data-testid="forum-info-rail">
  <div class="sticky top-4 flex flex-col gap-3">
    {#if managed && forum}
      <section class="rounded-xl border border-line bg-panel p-4">
        <div class="flex items-center justify-between gap-2">
          <h3 class="text-sm font-semibold text-ink">本吧管理</h3>
          <span
            class="inline-flex shrink-0 items-center gap-1.5 rounded-full px-2.5 py-1 text-xs font-medium {forum.patrol_enabled && data.patrolStatus?.running
              ? 'bg-ok-soft text-ok-text'
              : forum.patrol_enabled
                ? 'bg-warn-soft text-warn-text'
                : 'bg-sunken text-ink-3'}"
          >
            <ShieldCheck size={12} />{data.patrolForumLabel(forum)}
          </span>
        </div>
        <div class="mt-3 flex flex-col gap-2">
          <button
            type="button"
            class="flex h-8 w-full items-center justify-between rounded-lg bg-accent-soft px-3 text-xs text-accent-text hover:opacity-90"
            onclick={() => workspace.openPage('inbox')}
          >
            <span class="flex items-center gap-1.5"><Inbox size={13} />待审箱</span>
            <span class="font-semibold tabular-nums">{data.pending}</span>
          </button>
          <button
            type="button"
            class="flex h-8 w-full items-center gap-1.5 rounded-lg border border-line px-3 text-xs text-ink-2 hover:bg-hover hover:text-ink"
            onclick={onSelectPatrol}
          >
            <ScanSearch size={13} />自动巡检设置
          </button>
          <button
            type="button"
            class="flex h-8 w-full items-center gap-1.5 rounded-lg border border-line px-3 text-xs text-ink-2 hover:bg-hover hover:text-ink"
            onclick={onSelectKeywords}
          >
            <Repeat size={13} />关键词与规则
          </button>
          <button
            type="button"
            class="flex h-8 w-full items-center justify-between rounded-lg border border-line px-3 text-xs text-ink-2 hover:bg-hover hover:text-ink"
            onclick={() =>
              openWebUrl(
                webUrl.bawuIndex(forum.fname),
                forum.managed_by_account_id ?? undefined,
                `${forumTitle(forum.fname)} 吧务后台`,
              )}
          >
            <span>打开官方关键词与举报后台</span>
            <span aria-hidden="true">↗</span>
          </button>
        </div>
      </section>
    {:else}
      <section class="rounded-xl border border-line bg-panel p-4">
        <h3 class="text-sm font-semibold text-ink">本吧小贴士</h3>
        <p class="mt-2 text-xs leading-relaxed text-ink-2">
          发帖与回帖请遵守贴吧社区规范与本吧吧规，理性交流、友善互动。
        </p>
        <button
          type="button"
          class="btn btn-quiet mt-3 h-8 w-full justify-center text-xs text-ink-2"
          onclick={() =>
            forum
              ? onOpenOriginal(forum)
              : openWebUrl(webUrl.forum(displayFname), undefined, forumTitle(displayFname))}
        >
          <Globe size={13} />在贴吧网页版打开
        </button>
      </section>
    {/if}
  </div>
</aside>
