<script lang="ts">
  import { openWebUrl } from '$lib/actions';
  import { data } from '$lib/stores/data.svelte';
  import { isPrimaryUnmodifiedClick, openTiebaLink } from '$lib/stores/deeplink.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import { workspace } from '$lib/stores/workspace.svelte';
  import { parseRichSegments } from '$lib/utils/emoticons';
  import { linkTitles } from '$lib/utils/link-titles';
  import { describeLink } from '$lib/utils/rich-link';
  import { isTiebaLink, parseTiebaLink } from '$lib/utils/tieba-link';
  import FileText from 'lucide-svelte/icons/file-text';
  import Link from 'lucide-svelte/icons/link';
  import MessagesSquare from 'lucide-svelte/icons/messages-square';
  import User from 'lucide-svelte/icons/user';
  import TiebaEmoticon from './TiebaEmoticon.svelte';

  let { text, linkify = true }: { text: string; linkify?: boolean } = $props();
  const segments = $derived(parseRichSegments(text, { linkify }));
  const icons = { thread: FileText, forum: MessagesSquare, user: User, other: Link };
  let titles = $state<Record<number, string>>({});

  // 进入视口才查标题，避免长列表里的链接一次性打满请求
  const lookupTitle = (tid: number | undefined) => (node: HTMLElement) => {
    if (!tid || !linkify) return;
    const apply = () =>
      void linkTitles.resolve(tid).then((title) => {
        if (title) titles[tid] = title;
      });
    if (linkTitles.peek(tid) || typeof IntersectionObserver === 'undefined') return apply();
    const observer = new IntersectionObserver((entries) => {
      if (entries.some((entry) => entry.isIntersecting)) {
        observer.disconnect();
        apply();
      }
    });
    observer.observe(node);
    return () => observer.disconnect();
  };
</script>

<!-- 站外链接换一种颜色并在悬停时说明去向，贴吧内的链接会直接用本应用打开；#话题#可直达话题搜索；@用户可直接点开个人档案；贴吧经典表情以本地图片行内呈现 -->
{#each segments as part, i (i)}{#if part.kind === 'link'}{const view = $derived(describeLink(parseTiebaLink(part.href), part.text, part.label))}<a
      href={part.href}
      class="relative z-10 underline-offset-2 hover:underline {view ? 'break-words text-accent-text' : 'break-all text-warn-text decoration-dotted underline'}"
      title={view ? part.href : '站外链接，打开前请留意'}
      data-inline-link
      rel="noopener noreferrer"
      {@attach lookupTitle(view?.lookupTid)}
      onclick={(e) => {
        if (!isPrimaryUnmodifiedClick(e)) return;
        e.preventDefault();
        e.stopPropagation();
        if (isTiebaLink(part.href)) {
          void openTiebaLink(part.href, { source: 'in-app' });
        } else {
          openWebUrl(part.href);
        }
      }}>{#if view}{const Icon = $derived(icons[view.kind])}<Icon class="mr-0.5 inline-block size-[0.95em] align-[-0.12em]" aria-hidden="true" />{(view.lookupTid && (titles[view.lookupTid] ?? linkTitles.peek(view.lookupTid))) || view.text}{:else}{part.label ? `${part.label} (${part.text})` : part.text}{/if}</a
    >{:else if part.kind === 'topic'}{#if linkify}<button
        type="button"
        class="relative z-10 mr-1 inline cursor-pointer font-medium text-accent-text underline-offset-2 hover:underline"
        title={`搜索话题：${part.topic}`}
        data-inline-topic={part.topic}
        onclick={(e) => {
          e.preventDefault();
          e.stopPropagation();
          data.setSearchForumScope(null);
          data.searchQuery = part.topic;
          workspace.openPage('search');
        }}>{part.text}</button
      >{:else}<span class="mr-1 font-medium text-accent-text">{part.text}</span>{/if}{:else if part.kind === 'mention'}{#if linkify}<button
        type="button"
        class="relative z-10 inline cursor-pointer font-medium text-accent-text underline-offset-2 hover:underline"
        title={`查看 ${part.username} 的个人档案`}
        data-inline-mention={part.username}
        onclick={(e) => {
          e.stopPropagation();
          ui.openProfile(part.username);
        }}>{part.text}</button
      >{:else}<span class="font-medium text-accent-text">{part.text}</span>{/if}{:else if part.kind === 'emoticon'}<TiebaEmoticon spec={part.spec} name={part.spec.name} />{:else}{part.text}{/if}{/each}
