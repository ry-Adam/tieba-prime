<script lang="ts">
  import { openWebUrl } from '$lib/actions';
  import { data } from '$lib/stores/data.svelte';
  import { isPrimaryUnmodifiedClick, openTiebaLink } from '$lib/stores/deeplink.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import { workspace } from '$lib/stores/workspace.svelte';
  import { parseRichSegments } from '$lib/utils/emoticons';
  import { isTiebaLink } from '$lib/utils/tieba-link';
  import TiebaEmoticon from './TiebaEmoticon.svelte';

  let { text, linkify = true }: { text: string; linkify?: boolean } = $props();
  const segments = $derived(parseRichSegments(text, { linkify }));
  const isOutside = (href: string) => !isTiebaLink(href);
</script>

<!-- 站外链接换一种颜色并在悬停时说明去向，贴吧内的链接会直接用本应用打开；#话题#可直达话题搜索；@用户可直接点开个人档案；贴吧经典表情以本地图片行内呈现 -->
{#each segments as part, i (i)}{#if part.kind === 'link'}<a
      href={part.href}
      class="relative z-10 break-all underline-offset-2 hover:underline {isOutside(part.href) ? 'text-warn-text decoration-dotted underline' : 'text-accent-text'}"
      title={isOutside(part.href) ? '站外链接，打开前请留意' : undefined}
      data-inline-link
      rel="noopener noreferrer"
      onclick={(e) => {
        if (!isPrimaryUnmodifiedClick(e)) return;
        e.preventDefault();
        e.stopPropagation();
        if (isTiebaLink(part.href)) {
          void openTiebaLink(part.href, { source: 'in-app' });
        } else {
          openWebUrl(part.href);
        }
      }}>{part.text}</a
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
