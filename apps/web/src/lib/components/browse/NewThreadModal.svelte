<script lang="ts">
  import { tick } from 'svelte';
  import AlertCircle from 'lucide-svelte/icons/alert-circle';
  import ExternalLink from 'lucide-svelte/icons/external-link';
  import LoaderCircle from 'lucide-svelte/icons/loader-circle';
  import Send from 'lucide-svelte/icons/send';
  import Smile from 'lucide-svelte/icons/smile';
  import { openWebUrl, webUrl } from '$lib/actions';
  import { api } from '$lib/api';
  import { formatActionError } from '$lib/utils/error';
  import TiebaEmoticon from '$lib/components/browse/TiebaEmoticon.svelte';
  import Modal from '$lib/components/ui/Modal.svelte';
  import { data } from '$lib/stores/data.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import { EMOJI_PICKER_PRESETS } from '$lib/utils/emoticons';
  import { forumTitle } from '$lib/utils/format';

  interface CreatedThread {
    tid: number;
    pid: number;
    fid: number;
    fname: string;
    title: string;
    message: string;
  }

  interface Props {
    fid: number;
    fname: string;
    accountId?: string | null;
    onclose: () => void;
    oncreated?: (thread: CreatedThread) => void;
  }

  let { fid, fname, accountId = null, onclose, oncreated }: Props = $props();

  const TITLE_MAX = 60;
  let title = $state('');
  let content = $state('');
  let showEmoticons = $state(false);
  let submitting = $state(false);
  let error = $state<string | null>(null);
  let contentEl = $state<HTMLTextAreaElement>();

  const cleanFname = $derived(fname.replace(/吧$/, ''));
  const resolvedAccountId = $derived(accountId || data.defaultAccount?.id || undefined);
  const titleLen = $derived(title.trim().length);
  const canSubmit = $derived(!submitting && titleLen > 0 && titleLen <= TITLE_MAX && content.trim().length > 0);

  async function insertEmoticon(code: string) {
    if (!contentEl) {
      content += code;
      return;
    }
    const start = contentEl.selectionStart ?? content.length;
    const end = contentEl.selectionEnd ?? content.length;
    content = content.slice(0, start) + code + content.slice(end);
    const nextPos = start + code.length;
    await tick();
    contentEl.focus();
    contentEl.setSelectionRange(nextPos, nextPos);
  }

  async function submit() {
    if (submitting) return;
    const trimmedTitle = title.trim();
    const trimmedContent = content.trim();
    if (!trimmedTitle) {
      error = '请填写帖子标题';
      return;
    }
    if (trimmedTitle.length > TITLE_MAX) {
      error = `标题最多 ${TITLE_MAX} 个字`;
      return;
    }
    if (!trimmedContent) {
      error = '请填写帖子内容';
      return;
    }
    if (!resolvedAccountId) {
      error = '请先登录贴吧账号后再发帖';
      return;
    }

    submitting = true;
    error = null;
    try {
      const created = await api.createThread(fid, {
        fname: cleanFname,
        title: trimmedTitle,
        content: trimmedContent,
        account_id: resolvedAccountId,
      });
      ui.toast(created.message || '发帖成功', 'success');
      oncreated?.(created);
      onclose();
    } catch (e) {
      error = formatActionError('发帖失败', e);
    } finally {
      submitting = false;
    }
  }

  function openFallbackWeb() {
    openWebUrl(webUrl.forum(cleanFname), resolvedAccountId, forumTitle(cleanFname));
  }
</script>

<Modal title="发布新帖" {onclose} width={560} locked={submitting}>
  <div class="{ui.shortViewport || ui.imeOpen ? 'space-y-2.5' : 'space-y-3.5'}" data-testid="new-thread-modal">
    <div class="flex items-center gap-2 text-xs text-ink-2">
      <span>发往</span>
      <span class="inline-flex items-center rounded-full bg-accent-soft px-2.5 py-0.5 font-medium text-accent-text">
        {forumTitle(cleanFname)}
      </span>
    </div>

    <div>
      <div class="mb-1 flex items-center justify-between">
        <label for="new-thread-title" class="text-xs font-medium text-ink-2">标题</label>
        <span class="text-[11px] tabular-nums {title.length > TITLE_MAX ? 'text-danger-text' : 'text-ink-3'}">
          {title.length}/{TITLE_MAX}
        </span>
      </div>
      <input
        id="new-thread-title"
        type="text"
        class="field max-md:text-base pointer-coarse:text-base"
        placeholder="输入吸引人的标题…"
        maxlength={TITLE_MAX}
        disabled={submitting}
        bind:value={title}
        data-testid="new-thread-title"
      />
    </div>

    <div>
      <label for="new-thread-content" class="mb-1 block text-xs font-medium text-ink-2">正文</label>
      <textarea
        id="new-thread-content"
        bind:this={contentEl}
        rows={ui.shortViewport || ui.imeOpen ? 3 : 6}
        class="field resize-none py-2.5 max-md:text-base pointer-coarse:text-base {ui.shortViewport || ui.imeOpen ? 'min-h-[76px]' : 'min-h-[140px]'}"
        placeholder="分享你的想法、攻略或问题…"
        disabled={submitting}
        bind:value={content}
        data-testid="new-thread-content"
      ></textarea>
    </div>

    <!-- 贴吧原味表情快捷插入条 -->
    <div class="rounded-xl border border-line bg-sunken/45 p-2.5">
      <button
        type="button"
        class="flex w-full items-center justify-between text-xs font-medium text-ink-2 hover:text-ink"
        onclick={() => (showEmoticons = !showEmoticons)}
      >
        <span class="inline-flex items-center gap-1.5">
          <Smile size={14} />
          <span>贴吧表情</span>
        </span>
        <span class="text-[11px] text-ink-3">{showEmoticons ? '收起' : '展开'}</span>
      </button>
      {#if showEmoticons}
        <div class="mt-2 grid grid-cols-6 gap-1 sm:grid-cols-8 md:grid-cols-12" role="list" aria-label="贴吧常用表情">
          {#each EMOJI_PICKER_PRESETS as item (item.code)}
            <button
              type="button"
              class="inline-flex h-9 w-full items-center justify-center rounded-lg border border-transparent bg-panel/70 transition-colors hover:border-line hover:bg-hover active:scale-95"
              title={item.name}
              aria-label="插入表情 {item.name}"
              disabled={submitting}
              onclick={() => void insertEmoticon(item.code)}
            >
              <TiebaEmoticon name={item.name} sizeClass="size-6" />
            </button>
          {/each}
        </div>
      {/if}
    </div>

    {#if error}
      <div class="rounded-xl border border-danger/35 bg-danger-soft/50 p-3 text-xs text-danger-text" role="alert">
        <div class="flex items-start gap-2">
          <AlertCircle size={15} class="mt-0.5 shrink-0" />
          <div class="min-w-0 flex-1 space-y-2">
            <p class="leading-relaxed">{error}</p>
            <button
              type="button"
              class="inline-flex items-center gap-1 font-medium text-accent-text underline-offset-2 hover:underline"
              onclick={openFallbackWeb}
            >
              <span>用贴吧网页发帖</span>
              <ExternalLink size={12} />
            </button>
          </div>
        </div>
      </div>
    {/if}
  </div>

  {#snippet footer()}
    <button type="button" class="btn pointer-coarse:min-h-10" disabled={submitting} onclick={onclose}>取消</button>
    <button
      type="button"
      class="btn btn-primary gap-1.5 pointer-coarse:min-h-10"
      disabled={!canSubmit}
      data-testid="new-thread-submit"
      onclick={() => void submit()}
    >
      {#if submitting}
        <LoaderCircle size={14} class="animate-spin" />
        <span>正在发布…</span>
      {:else}
        <Send size={14} />
        <span>发布</span>
      {/if}
    </button>
  {/snippet}
</Modal>
