<script lang="ts">
  import EyeOff from 'lucide-svelte/icons/eye-off';
  import type { ThreadSummary } from '$lib/types';
  import Badge from '../ui/Badge.svelte';

  interface Props {
    /** 折叠条左侧的说明，例如标题或楼层 */
    note?: string;
    badges: ThreadSummary['badges'];
    onexpand: () => void;
  }
  let { note = '', badges, onexpand }: Props = $props();
</script>

<!-- 规则折叠或隐藏的内容留一条细条，点开就能看，不会无声消失 -->
<button
  class="flex min-h-9 w-full items-center gap-2 border-b border-line bg-sunken px-5 py-1.5 text-left text-xs text-ink-3 hover:text-ink-2 max-md:px-4"
  aria-expanded="false"
  onclick={onexpand}
>
  <EyeOff size={13} class="shrink-0" />
  {#if note}<span class="min-w-0 truncate text-ink-2">{note}</span>{/if}
  <span class="shrink-0">已按逛吧规则折叠（点击查看）</span>
  <span class="ml-auto flex shrink-0 items-center gap-1 max-md:hidden">{#each badges as badge, i (i)}<Badge tone={badge.tone}>{badge.label}</Badge>{/each}</span>
</button>
