<script lang="ts">
  import { data } from '$lib/stores/data.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import type { AuthorBrief } from '$lib/types';
  import { displayName } from '$lib/utils/format';
  import Avatar from '../ui/Avatar.svelte';
  let { author = null, size = 36 }: { author?: AuthorBrief | null; size?: number } = $props();
  /** 小头像在触屏上补足点按范围，再用负边距抵消，不影响排版 */
  const pad = $derived(Math.max(0, Math.ceil((36 - size) / 2)));
  function open() {
    if (!author?.portrait) return;
    data.seedUser({
      portrait: author.portrait,
      nick_name: author.nick_name,
      user_name: author.user_name,
      avatar_url: author.avatar_url,
      level: author.level,
      ip_location: author.ip_location,
      is_bawu: author.is_bawu,
      local_note: author.local_note,
    });
    ui.openProfile(author.portrait);
  }
</script>

<button
  class="relative z-10 h-fit shrink-0 rounded-full transition-opacity hover:opacity-85 pointer-coarse:-m-(--pad) pointer-coarse:p-(--pad)"
  style:--pad="{pad}px"
  aria-label="查看 {displayName(author)} 的档案"
  onclick={open}><Avatar src={author?.avatar_url ?? ''} name={displayName(author)} {size} /></button
>
