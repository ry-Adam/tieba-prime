<script lang="ts">
  import ChevronsUpDown from 'lucide-svelte/icons/chevrons-up-down';
  import type { Forum } from '$lib/types';
  import { forumTitle } from '$lib/utils/format';
  import { bawuRole } from '$lib/utils/labels';
  import Avatar from './Avatar.svelte';
  import { openMenu } from './Menu.svelte';

  interface Props {
    forums: Forum[];
    value: number | null;
    label: string;
    disabled?: boolean;
    onchange: (fid: number) => void;
  }
  let { forums, value, label, disabled = false, onchange }: Props = $props();
  const current = $derived(forums.find((f) => f.fid === value));
</script>

<button
  type="button"
  class="field flex h-11! max-w-80 items-center gap-2.5 text-left"
  aria-haspopup="menu"
  aria-label="{label}：{current ? forumTitle(current.fname) : '未选择'}"
  {disabled}
  onclick={(e) =>
    openMenu(
      e,
      forums.map((f) => ({
        label: forumTitle(f.fname),
        hint: bawuRole[f.bawu_role],
        avatar: { src: f.avatar_url, name: f.fname },
        checked: f.fid === value,
        run: () => onchange(f.fid),
      })),
    )}
>
  {#if current}
    <Avatar src={current.avatar_url} name={current.fname} size={26} square />
    <span class="min-w-0 flex-1 truncate font-medium">{forumTitle(current.fname)}</span>
    <span class="shrink-0 text-xs text-ink-3">{bawuRole[current.bawu_role]}</span>
  {:else}<span class="flex-1 text-ink-3">选择贴吧</span>{/if}
  <ChevronsUpDown size={14} class="shrink-0 text-ink-3" />
</button>
