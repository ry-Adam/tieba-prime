<script lang="ts">
  import { ui, type AskOptions } from '$lib/stores/ui.svelte';
  import { isImeComposing } from '$lib/utils/keyboard';
  import Modal from './Modal.svelte';

  let { ask }: { ask: AskOptions } = $props();
  // svelte-ignore state_referenced_locally
  let option = $state(ask.option?.checked ?? false);
  // svelte-ignore state_referenced_locally
  let text = $state(ask.input?.value ?? '');
</script>

<Modal title={ask.title} width={420} onclose={() => ui.answer(false)}>
  {#if ask.body}<p class="text-base whitespace-pre-line text-ink-2">{ask.body}</p>{/if}
  {#if ask.input}
    <label class="mt-4 block">
      {#if ask.input.label}<span class="mb-1.5 block text-xs font-medium text-ink-2">{ask.input.label}</span>{/if}
      <input
        class="field w-full"
        bind:value={text}
        placeholder={ask.input.placeholder ?? ''}
        maxlength={ask.input.maxLength}
        onkeydown={(e) => {
          if (e.key === 'Enter' && !isImeComposing(e)) {
            e.preventDefault();
            ui.answer(true, option, text);
          }
        }}
      />
    </label>
    {#if ask.input.presets?.length}
      <div class="mt-2 flex flex-wrap gap-1.5" role="group" aria-label="快捷理由">
        {#each ask.input.presets as preset (preset)}
          <button
            type="button"
            class="h-6 rounded-full border px-2.5 text-[11px] transition-colors {text.trim() === preset
              ? 'border-accent/45 bg-accent-soft font-medium text-accent-text'
              : 'border-line bg-sunken text-ink-2 hover:border-line-strong hover:text-ink'}"
            onclick={() => {
              text = text.trim() === preset ? '' : preset;
            }}
          >
            {preset}
          </button>
        {/each}
      </div>
    {/if}
  {/if}
  {#if ask.option}
    <label class="mt-4 flex items-center gap-2 text-sm"><input type="checkbox" bind:checked={option} />{ask.option.label}</label>
  {/if}
  {#snippet footer()}
    <button class="btn" onclick={() => ui.answer(false)}>取消</button>
    <!-- svelte-ignore a11y_autofocus -->
    <button autofocus={!ask.input} class="btn {ask.danger ? 'btn-danger' : 'btn-primary'}" onclick={() => ui.answer(true, option, text)}
      >{ask.okLabel}</button
    >
  {/snippet}
</Modal>
