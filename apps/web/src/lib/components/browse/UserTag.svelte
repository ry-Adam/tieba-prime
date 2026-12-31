<script lang="ts">
  import { data } from '$lib/stores/data.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import type { AuthorBrief } from '$lib/types';
  import { displayName, hasInvisibleNickname, levelTier } from '$lib/utils/format';
  import { noteColor } from '$lib/utils/labels';
  import Badge from '../ui/Badge.svelte';

  let { author, op = false, strong = false }: { author: AuthorBrief; op?: boolean; strong?: boolean } = $props();
  const note = $derived(data.noteOf(author));
  const remarks = $derived(note ? [note.alias, ...note.tags].filter(Boolean) : []);
  function open() {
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
  class="relative z-10 min-w-0 truncate rounded text-left hover:text-accent-text pointer-coarse:py-1 {strong ? 'font-medium text-ink' : 'text-ink-2'}"
  onclick={open}>{displayName(author)}</button
>
{#if hasInvisibleNickname(author)}
  <span class="inline-flex h-4 shrink-0 items-center rounded-full bg-warn-soft px-1.5 text-[10px] leading-none font-medium whitespace-nowrap text-warn-text">隐形昵称</span>
{/if}
{#if op}<Badge tone="info">楼主</Badge>{/if}
{#if author.is_bawu}<Badge tone="success">吧务</Badge>{/if}
{#if author.level > 0}<span class="lv-diamond {levelTier(author.level)} shrink-0" title="本吧等级 Lv.{author.level}"><span>{author.level}</span></span>{/if}
{#if note && remarks.length}
  <button
    class="relative z-10 inline-flex h-5 max-w-40 min-w-0 items-center rounded-md px-1.5 text-xs"
    style:--c={noteColor(note.color)}
    style:background="color-mix(in srgb, var(--c) 13%, transparent)"
    style:color="color-mix(in srgb, var(--c) 68%, var(--ink))"
    title={note.memo || '你的备注'}
    onclick={() => ui.openProfile(author.portrait)}><span class="truncate">{remarks.join(' · ')}</span></button
  >
{/if}
{#if note?.is_whitelisted}<Badge tone="success">白名单</Badge>{/if}
