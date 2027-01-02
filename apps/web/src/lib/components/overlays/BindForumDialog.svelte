<script lang="ts">
  import Select from '$lib/components/ui/Select.svelte';
  import { api, errorText } from '$lib/api';
  import { data } from '$lib/stores/data.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import { workspace } from '$lib/stores/workspace.svelte';
  import { displayName, forumTitle } from '$lib/utils/format';
  import { bawuRole } from '$lib/utils/labels';
  import Field from '../ui/Field.svelte';
  import Modal from '../ui/Modal.svelte';

  let { initial }: { initial: string } = $props();
  // svelte-ignore state_referenced_locally
  let fname = $state(initial);
  let accountId = $state('');
  let busy = $state(false);
  let error = $state<string | null>(null);
  const formId = $props.id();
  const close = () => (ui.bindingForum = null);

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    const name = fname.trim();
    if (!name) return;
    busy = true;
    error = null;
    try {
      const forum = await api.bindForum(name, accountId || null);
      data.forums.value = [...data.forums.value.filter((f) => f.fid !== forum.fid), forum];
      if (forum.bawu_role !== 'none') void data.refreshModerationReminders(true);
      close();
      workspace.openForum(forum.fid, forum.fname);
      ui.toast(
        forum.bawu_role === 'none' ? `已添加${forumTitle(forum.fname)}` : `已添加${forumTitle(forum.fname)}，你是这里的${bawuRole[forum.bawu_role]}`,
        'success',
      );
    } catch (e) {
      error = errorText(e);
      busy = false;
    }
  }
</script>

<Modal title={initial ? `进入${forumTitle(initial)}` : '添加贴吧'} width={420} locked={busy} onclose={close}>
  <form id={formId} class="flex flex-col gap-4" onsubmit={submit}>
    <Field label="吧名">
      <!-- svelte-ignore a11y_autofocus -->
      <input autofocus class="field" bind:value={fname} placeholder="例如：显卡" />
    </Field>
    {#if data.accounts.value.length > 1}
      <Field label="使用账号">
        <Select
          class="w-full"
          title="选择使用账号"
          bind:value={accountId}
          options={[{ value: '', label: '自动选择' }, ...data.accounts.value.map((account) => ({ value: account.id, label: account.label || displayName(account) }))]}
        />
      </Field>
    {/if}
    {#if error}<p class="text-sm text-danger-text" role="alert">{error}</p>{/if}
  </form>
  {#snippet footer()}
    <button class="btn" disabled={busy} onclick={close}>取消</button>
    <button class="btn btn-primary" form={formId} disabled={busy || !fname.trim()}>{busy ? '正在添加…' : '添加并进入'}</button>
  {/snippet}
</Modal>
