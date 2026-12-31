<script lang="ts">
  import Ellipsis from 'lucide-svelte/icons/ellipsis';
  import MessageSquare from 'lucide-svelte/icons/message-square';
  import ThumbsUp from 'lucide-svelte/icons/thumbs-up';
  import { agree } from '$lib/stores/agree.svelte';
  import { data } from '$lib/stores/data.svelte';
  import { readingPrefs } from '$lib/stores/prefs.svelte';
  import { swrCache } from '$lib/stores/swr-cache';
  import { workspace } from '$lib/stores/workspace.svelte';
  import type { ThreadSummary } from '$lib/types';
  import { countText, displayName, fullTime, timeAgo } from '$lib/utils/format';
  import { prefetchOnIntent } from '$lib/utils/prefetch';
  import Badge from '../ui/Badge.svelte';
  import { openContextMenu, openMenu } from '../ui/Menu.svelte';
  import AuthorAvatar from './AuthorAvatar.svelte';
  import { threadMenu } from './content-menu';
  import FoldBar from './FoldBar.svelte';
  import ImageGrid from './ImageGrid.svelte';
  import RichText from './RichText.svelte';
  import UserTag from './UserTag.svelte';

  let {
    thread,
    forumFid = 0,
    onremove,
  }: {
    thread: ThreadSummary;
    /** 列表所在的吧；帖子自身没带吧编号时用它 */
    forumFid?: number;
    onremove: () => void;
  } = $props();
  const fid = $derived(thread.fid || forumFid);
  const agreed = $derived(agree.isAgreed(thread.tid));
  const agreeNum = $derived(agree.countOf(thread.tid, thread.agree_num));
  let expanded = $state(false);
  const mode = $derived(thread.display_mode);
  const reading = $derived(workspace.tabs.some((t) => t.id === `thread:${thread.tid}` && workspace.sideOf(t.id)));
  const open = (background = false, focusReplies = false) => {
    readingPrefs.markRead(thread.tid);
    swrCache.seedThreadPreview({
      tid: thread.tid,
      fid,
      fname: thread.fname,
      forum_avatar: data.forum(fid)?.avatar_url || swrCache.getForumPreview(fid)?.avatar_url || undefined,
      title: thread.title,
      author_name: displayName(thread.author),
      author_avatar: thread.author.avatar_url,
      author_portrait: thread.author.portrait,
      author_level: thread.author.level,
      author_ip: thread.author.ip_location || undefined,
      author_is_bawu: thread.author.is_bawu,
      author_user_id: thread.author.user_id || undefined,
      author_tieba_uid: thread.author.tieba_uid || undefined,
      author_user_name: thread.author.user_name || undefined,
      reply_num: thread.reply_num,
      view_num: thread.view_num,
      agree_num: thread.agree_num,
      create_time: thread.create_time,
      excerpt: thread.snippet,
      is_good: thread.is_good,
      is_top: thread.is_top,
      images: thread.images.length ? thread.images : undefined,
    });
    data.seedThread(thread);
    workspace.openThread({ tid: thread.tid, fid: fid || undefined, title: thread.title, focusReplies }, { background });
  };
  /** 行内小按钮盖在整行点击区上，点了只做自己的事 */
  const tap = (run: () => void) => (event: MouseEvent) => {
    event.stopPropagation();
    event.preventDefault();
    run();
  };
</script>

{#if (mode === 'collapsed' || mode === 'hidden') && !expanded}
  <FoldBar note={mode === 'collapsed' ? thread.title : ''} badges={thread.badges} onexpand={() => (expanded = true)} />
{:else}
  <!-- 右键只是快捷方式，同样的操作在「…」里都有 -->
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <article
    class="group relative flex gap-2.5 border-b border-line px-4 py-2.5 transition-colors hover:bg-hover max-md:px-3.5 {mode === 'highlighted'
      ? 'bg-accent-soft'
      : reading
        ? 'bg-hover'
        : ''} {mode === 'dimmed' ? 'opacity-50 focus-within:opacity-100 hover:opacity-100' : ''}"
    oncontextmenu={(e) => openContextMenu(e, threadMenu(thread, onremove))}
    {@attach prefetchOnIntent(() => swrCache.prefetchThread(thread.tid, fid))}
  >
    <AuthorAvatar author={thread.author} size={26} />
    <div class="min-w-0 flex-1">
      <div class="flex min-h-4 items-center gap-1.5 text-[12px]">
        <UserTag author={thread.author} />
        <time class="ml-auto shrink-0 text-[11px] text-ink-3 tabular-nums" title={fullTime(thread.last_time)}>{timeAgo(thread.last_time || thread.create_time)}</time>
      </div>
      <h3 class="mt-0.5 text-[length:var(--read-font-size,13.5px)] leading-[1.35] font-semibold text-pretty">
        <span
          role="button"
          tabindex="0"
          class="cursor-pointer text-left after:absolute after:inset-0 {readingPrefs.isRead(thread.tid) ? 'text-ink-2' : 'text-ink'}"
          onclick={(e) => {
            open(e.metaKey || e.ctrlKey);
          }}
          onauxclick={(e) => {
            if (e.button === 1) {
              open(true);
            }
          }}
          onkeydown={(e) => {
            if (e.target !== e.currentTarget) return;
            if (e.key === 'Enter' || e.key === ' ') {
              e.preventDefault();
              open(e.metaKey || e.ctrlKey);
            }
          }}><RichText text={thread.title || '（无标题）'} /></span
        >
      </h3>
      {#if thread.snippet && thread.snippet !== thread.title}
        <p class="read mt-1.5 line-clamp-2 text-[length:var(--read-sub-size,12px)] leading-[1.45] text-ink-2"><RichText text={thread.snippet} /></p>
      {/if}
      {#if thread.images.length}<ImageGrid images={thread.images} compact isVideo={/^\s*[[【]视频[\]】]/.test(thread.title || '')} />{/if}
      <div class="mt-1 flex min-h-6 items-center gap-1 text-[11px] text-ink-3 tabular-nums">
        <button
          type="button"
          class="relative z-10 -ml-1.5 inline-flex h-6 items-center gap-1 rounded-md px-1.5 transition-colors hover:bg-press hover:text-ink max-md:min-h-8 max-md:px-2 pointer-coarse:min-h-8 pointer-coarse:px-2"
          data-testid="thread-row-reply"
          aria-label="查看回复，共 {thread.reply_num} 条"
          title="回复"
          onclick={tap(() => open(false, true))}
        >
          <MessageSquare size={12.5} />{countText(thread.reply_num)}
        </button>
        <button
          type="button"
          class="relative z-10 inline-flex h-6 items-center gap-1 rounded-md px-1.5 transition-colors hover:bg-press active:scale-95 max-md:min-h-8 max-md:px-2 pointer-coarse:min-h-8 pointer-coarse:px-2 {agreed
            ? 'font-medium text-accent-text'
            : 'hover:text-ink'}"
          data-testid="thread-row-agree"
          aria-label="{agreed ? '取消点赞' : '点赞'}，共 {agreeNum} 个赞"
          aria-pressed={agreed}
          title={agreed ? '取消点赞' : '赞'}
          onclick={tap(() => void agree.toggle({ tid: thread.tid, fid, agreeNum: thread.agree_num }))}
        >
          <ThumbsUp size={12.5} class={agreed ? 'fill-current' : ''} />{countText(agreeNum)}
        </button>
        {#if thread.author.ip_location && !readingPrefs.hideIpLocation}<span>{thread.author.ip_location}</span>{/if}
        <span class="flex min-w-0 items-center gap-1 overflow-hidden">
          {#if thread.is_good}<Badge tone="warn">精品</Badge>{/if}
          {#each thread.badges as badge, i (i)}<Badge tone={badge.tone}>{badge.label}</Badge>{/each}
        </span>
        <button
          class="relative z-10 ml-auto flex size-6 items-center justify-center rounded-md hover:bg-press hover:text-ink max-md:size-8 pointer-coarse:size-8"
          aria-label="更多操作"
          onclick={(e) => openMenu(e, threadMenu(thread, onremove))}><Ellipsis size={14} /></button
        >
      </div>
    </div>
  </article>
{/if}
