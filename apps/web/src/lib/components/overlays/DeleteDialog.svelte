<script lang="ts">
  import { recover } from '$lib/actions';
  import { api, errorText } from '$lib/api';
  import { data } from '$lib/stores/data.svelte';
  import { swrCache } from '$lib/stores/swr-cache';
  import { ui, type DeleteTarget } from '$lib/stores/ui.svelte';
  import BanReasonField from '../ui/BanReasonField.svelte';
  import DaysPicker from '../ui/DaysPicker.svelte';
  import Modal from '../ui/Modal.svelte';

  let { target }: { target: DeleteTarget } = $props();
  // svelte-ignore state_referenced_locally
  let block = $state(target.withBlock);
  // svelte-ignore state_referenced_locally
  let cascade = $state(target.cascade);
  let days = $state(1);
  let reason = $state('');
  let busy = $state(false);

  const wholeThread = $derived(target.pid === null || cascade);
  const verb = $derived(`删除${wholeThread ? '整帖' : ''}${block ? `并封禁 ${days} 天` : ''}`);
  const close = () => (ui.deleting = null);

  async function submit() {
    busy = true;
    const { fid, tid, pid, onDone } = target;
    const [alsoBlock, whole, done] = [block, wholeThread, verb];
    try {
      const result = await api.deleteContent({
        account_id: null,
        fid,
        tid,
        pid,
        cascade_thread: cascade,
        also_block_days: block ? days : null,
        target_portrait: target.portrait,
        reason: reason.trim() || null,
      });
      if (whole) {
        swrCache.removeThread(tid);
        data.markThreadDeleted(tid);
      }
      close();
      onDone?.();
      // 删除和封禁是两步，封禁没成功时不能笼统说都办好了，并展示后端返回的 block_error
      const missed = alsoBlock && result.blocked === false;
      const blockErr = missed && result.block_error?.trim() ? `：${result.block_error.trim()}` : '';
      ui.toast(
        missed ? `内容已删除，但封禁失败${blockErr}` : `已${done}`,
        missed ? 'danger' : 'success',
        missed
          ? {
              label: '去封禁',
              run: () => {
                data.seedUser({ portrait: target.portrait, nick_name: target.authorName });
                ui.openProfile(target.portrait, true);
              },
            }
          : { label: '恢复内容', run: () => void recover({ fid, tid, pid: whole ? null : pid }) },
      );
    } catch (e) {
      ui.toast(errorText(e), 'danger');
      busy = false;
    }
  }
</script>

<Modal title={wholeThread ? '删除整帖' : '删除这条内容'} width={460} locked={busy} onclose={close}>
  <p class="text-ink-2">{target.authorName} 发布于「{target.title || '无标题'}」</p>
  <fieldset class="mt-4 flex min-w-0 flex-col gap-4" disabled={busy}>
    {#if target.pid !== null && target.isThreadAuthor}
      <label class="flex items-start gap-2.5"><input type="checkbox" class="mt-1" bind:checked={cascade} /><span>TA 是楼主，连同整帖一起删除</span></label>
    {/if}
    <label class="flex items-start gap-2.5"><input type="checkbox" class="mt-1" bind:checked={block} /><span>同时在本吧封禁 TA</span></label>
    {#if block}
      <DaysPicker bind:value={days} />
      <BanReasonField
        bind:value={reason}
        label="封禁理由"
        placeholder="输入自定义封禁理由（选填，会展示给对方）"
        testId="delete-ban-reason"
      />
    {/if}
  </fieldset>
  {#snippet footer()}
    <button class="btn" disabled={busy} onclick={close}>取消</button>
    <button class="btn btn-danger" disabled={busy} onclick={submit}>{busy ? '正在处理…' : verb}</button>
  {/snippet}
</Modal>
