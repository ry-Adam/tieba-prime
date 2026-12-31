<script lang="ts">
  import Pencil from 'lucide-svelte/icons/pencil';
  import { errorText } from '$lib/api';
  import { data } from '$lib/stores/data.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import type { UserCard, UserLocalNote } from '$lib/types';
  import { displayName } from '$lib/utils/format';
  import { NOTE_COLORS, noteColor } from '$lib/utils/labels';
  import Field from '../ui/Field.svelte';
  import ListInput from '../ui/ListInput.svelte';
  import Switch from '../ui/Switch.svelte';

  let { card, onsaved }: { card: UserCard; onsaved: (note: UserLocalNote) => void } = $props();
  let draft = $state<UserLocalNote | null>(null);
  let busy = $state(false);
  let trackedPortrait = $state('');
  let saveSeq = 0;

  $effect(() => {
    const portrait = card.portrait;
    if (trackedPortrait && trackedPortrait !== portrait) {
      saveSeq += 1;
      draft = null;
      busy = false;
    }
    trackedPortrait = portrait;
  });

  const note = $derived(card.local_note);
  const hasRemark = $derived(!!note && !!(note.alias || note.memo || note.tags.length));
  const current = (): UserLocalNote =>
    note
      ? $state.snapshot(note)
      : {
          portrait: card.portrait,
          alias: '',
          tags: [],
          color: 'gray',
          is_whitelisted: false,
          memo: '',
          violation_count: 0,
          updated_at: new Date().toISOString(),
        };

  async function save(next: UserLocalNote) {
    const mySeq = ++saveSeq;
    const targetPortrait = card.portrait;
    busy = true;
    try {
      const saved = await data.saveNote(
        { ...next, updated_at: new Date().toISOString() },
        { name: displayName(card), avatar_url: card.avatar_url },
      );
      if (mySeq !== saveSeq || card.portrait !== targetPortrait) return;
      onsaved(saved);
      draft = null;
    } catch (e) {
      if (mySeq !== saveSeq || card.portrait !== targetPortrait) return;
      ui.toast(errorText(e), 'danger');
    } finally {
      if (mySeq === saveSeq) busy = false;
    }
  }
</script>

<section class="card px-4 py-3">
  {#if draft}
    <form
      class="flex flex-col gap-3 pb-1"
      onsubmit={(e) => {
        e.preventDefault();
        if (draft) void save($state.snapshot(draft));
      }}
    >
      <Field label="备注名"><input class="field" bind:value={draft.alias} maxlength="20" placeholder="逛贴时显示在 TA 的名字旁边" /></Field>
      <Field label="标签" group><ListInput bind:values={draft.tags} label="标签" placeholder="例如：引战、广告号" /></Field>
      <Field label="颜色" group>
        <div class="flex flex-wrap gap-2 pointer-coarse:gap-1">
          {#each NOTE_COLORS as color (color.id)}
            <button
              type="button"
              class="size-6 rounded-full border-2 border-panel transition-shadow pointer-coarse:size-9"
              style:background={color.value}
              style:box-shadow={draft.color === color.id ? `0 0 0 2px ${color.value}` : 'none'}
              aria-label={color.label}
              aria-pressed={draft.color === color.id}
              onclick={() => draft && (draft.color = color.id)}
            ></button>
          {/each}
        </div>
      </Field>
      <Field label="详细说明"><textarea class="field" rows="2" bind:value={draft.memo} placeholder="只保存在你这里，对方看不到"></textarea></Field>
      <div class="flex justify-end gap-2">
        <button type="button" class="btn" disabled={busy} onclick={() => (draft = null)}>取消</button>
        <button class="btn btn-primary" disabled={busy}>保存备注</button>
      </div>
    </form>
  {:else}
    <button class="flex w-full items-start gap-2.5 text-left pointer-coarse:min-h-9 pointer-coarse:items-center" onclick={() => (draft = current())}>
      <span class="min-w-0 flex-1">
        {#if note && hasRemark}
          <span class="flex flex-wrap items-center gap-1.5">
            <span class="size-2.5 rounded-full" style:background={noteColor(note.color)}></span>
            {#if note.alias}<span class="font-medium">{note.alias}</span>{/if}
            {#each note.tags as tag (tag)}<span class="rounded-md bg-sunken px-1.5 text-xs leading-5 text-ink-2">{tag}</span>{/each}
          </span>
          {#if note.memo}<span class="read mt-1 block text-sm text-ink-2">{note.memo}</span>{/if}
        {:else}<span class="text-ink-2">添加备注和标签</span>{/if}
      </span>
      <Pencil size={14} class="mt-1 shrink-0 text-ink-3" />
    </button>
  {/if}
  <div class="mt-3 flex items-center gap-3 border-t border-line pt-3 text-sm">
    <span class="flex-1">白名单<span class="block text-xs text-ink-3">巡检和批量处置都会跳过 TA</span></span>
    <Switch
      checked={note?.is_whitelisted ?? false}
      disabled={busy || !!draft}
      label="白名单"
      onchange={(value) => save({ ...current(), is_whitelisted: value })}
    />
  </div>
</section>
