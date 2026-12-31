<script lang="ts">
  import { isImeComposing } from '$lib/utils/keyboard';
  import Copy from 'lucide-svelte/icons/copy';
  import ExternalLink from 'lucide-svelte/icons/external-link';
  import LoaderCircle from 'lucide-svelte/icons/loader-circle';
  import RefreshCw from 'lucide-svelte/icons/refresh-cw';
  import Send from 'lucide-svelte/icons/send';
  import Sparkles from 'lucide-svelte/icons/sparkles';
  import { copyText, openWebUrl, webUrl } from '$lib/actions';
  import { ApiError, api, errorText } from '$lib/api';
  import { formatActionError } from '$lib/utils/error';
  import Modal from '$lib/components/ui/Modal.svelte';
  import { data } from '$lib/stores/data.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import { workspace } from '$lib/stores/workspace.svelte';
  import type { DraftReplyStyle } from '$lib/types';

  interface Props {
    tid: number;
    fid: number;
    fname: string;
    title: string;
    replyToPid?: number | null;
    accountId?: string | null;
    onclose: () => void;
    onPublished?: () => void;
  }

  let { tid, fid, fname, title, replyToPid = null, accountId = null, onclose, onPublished }: Props = $props();

  const STYLES: Array<{ value: DraftReplyStyle; label: string }> = [
    { value: 'helpful', label: '理性解答' },
    { value: 'casual', label: '轻松交流' },
    { value: 'moderator', label: '吧务提醒' },
    { value: 'summary', label: '要点总结' },
  ];

  let style = $state<DraftReplyStyle>('helpful');
  let userHint = $state('');
  let draft = $state('');
  let meta = $state<{ providerName: string; model: string } | null>(null);
  let busy = $state(false);
  let publishing = $state(false);
  let error = $state<string | null>(null);
  let needsCaptcha = $state(false);
  let missingModelError = $state(false);

  function isLocalEndpoint(baseUrl: string): boolean {
    try {
      const host = new URL(baseUrl).hostname.toLowerCase();
      return host === 'localhost' || host === '127.0.0.1' || host === '::1' || host === '[::1]';
    } catch {
      return false;
    }
  }

  const hasUsableProvider = $derived(
    data.providers.value.some((p) => {
      if (!p.enabled) return false;
      const base = p.base_url.trim();
      if (!base || !p.model_name.trim()) return false;
      return p.has_api_key || p.protocol === 'ollama' || isLocalEndpoint(base);
    }),
  );
  const needsModelSetup = $derived((data.providers.loaded && !hasUsableProvider) || missingModelError);

  $effect(() => {
    data.providers.ensure();
  });

  function gotoModels() {
    onclose();
    workspace.openSettings('models');
  }

  async function generate() {
    if (busy) return;
    if (needsModelSetup) {
      gotoModels();
      return;
    }
    busy = true;
    error = null;
    needsCaptcha = false;
    missingModelError = false;
    try {
      const res = await api.draftReply({
        tid,
        fid,
        fname,
        reply_to_pid: replyToPid ?? null,
        style,
        user_hint: userHint.trim() || null,
        account_id: accountId ?? null,
      });
      draft = res.draft;
      meta = { providerName: res.provider_name, model: res.model };
    } catch (e) {
      const msg = errorText(e);
      if (e instanceof ApiError && e.status === 400 && msg.includes('模型接口')) {
        missingModelError = true;
        error = null;
      } else {
        error = msg;
      }
    } finally {
      busy = false;
    }
  }

  async function copyDraft() {
    const text = draft.trim();
    if (!text) return;
    await copyText(text, '已复制内容');
  }

  async function publishDraft() {
    const text = draft.trim();
    if (!text || publishing || busy) return;
    if (!fid || !fname.trim()) {
      error = '缺少贴吧信息，请先复制内容后在帖子内发表';
      return;
    }
    const resolvedAccountId = accountId ?? data.defaultAccount?.id ?? null;
    if (!resolvedAccountId) {
      ui.toast('请先登录贴吧账号后再发表', 'info');
      ui.openLogin();
      return;
    }
    publishing = true;
    error = null;
    needsCaptcha = false;
    try {
      const res = await api.replyThread(tid, {
        account_id: resolvedAccountId,
        fid,
        fname,
        content: text,
        quote_id: replyToPid ?? null,
        floor_num: null,
        reply_uid: null,
      });
      if (res.needs_captcha) {
        needsCaptcha = true;
        error = res.message || '当前需要完成安全验证';
        return;
      }
      ui.toast(res.message || '发表成功', 'success');
      onPublished?.();
      onclose();
    } catch (e) {
      error = formatActionError('发表失败', e);
    } finally {
      publishing = false;
    }
  }
</script>

<Modal title="AI 帮写回复草稿" width={520} {onclose}>
  {#if needsModelSetup}
    <div class="flex flex-col items-center gap-3 py-6 text-center" data-testid="draft-reply-no-model">
      <span class="flex size-10 items-center justify-center rounded-xl bg-accent-soft text-accent-text">
        <Sparkles size={20} />
      </span>
      <p class="text-sm font-medium text-ink">还没有可用的模型接口</p>
      <p class="max-w-[320px] text-xs leading-relaxed text-ink-3">
        配置任意一个模型接口后，就能根据帖子内容起草可编辑的回复草稿。
      </p>
      <button type="button" class="btn btn-primary mt-1 h-9 px-4 text-sm" onclick={gotoModels}>
        去配置模型接口
      </button>
    </div>
  {:else}
    <div class="flex flex-col gap-3.5">
      <p class="line-clamp-1 text-sm text-ink-2">{title}</p>

      <div class="grid grid-cols-4 gap-1.5 max-sm:grid-cols-2" role="radiogroup" aria-label="回复风格">
        {#each STYLES as option (option.value)}
          <button
            type="button"
            role="radio"
            aria-checked={style === option.value}
            class="h-9 rounded-lg border px-2 text-xs font-medium transition-colors {style === option.value
              ? 'border-accent bg-accent-soft text-accent-text'
              : 'border-line bg-panel text-ink-2 hover:border-line-strong hover:text-ink'}"
            onclick={() => (style = option.value)}
          >
            {option.label}
          </button>
        {/each}
      </div>

      <input
        type="text"
        class="field h-9 w-full text-sm"
        placeholder="补充一句要求（可选）"
        maxlength={200}
        bind:value={userHint}
        onkeydown={(e) => {
          if (e.key === 'Enter' && !isImeComposing(e)) {
            e.preventDefault();
            void generate();
          }
        }}
      />

      {#if error}
        <div class="rounded-lg bg-danger-soft px-3 py-2 text-xs text-danger-text" role="alert">
          <p>{error}</p>
          {#if needsCaptcha}
            <button
              type="button"
              class="mt-1.5 inline-flex items-center gap-1 rounded-md border border-line bg-panel px-2.5 py-1 text-[11px] font-medium text-ink transition-colors hover:bg-hover"
              onclick={() => openWebUrl(webUrl.thread(tid), accountId ?? undefined, title)}
            >
              <ExternalLink size={12} />前往网页完成验证
            </button>
          {/if}
        </div>
      {/if}

      <div class="flex flex-col gap-1.5">
        <textarea
          class="field min-h-[140px] w-full resize-y py-2.5 text-sm leading-relaxed"
          placeholder="点击「生成草稿」后，可在这里自由修改"
          bind:value={draft}
        ></textarea>
        {#if meta}
          <p class="text-right text-[11px] text-ink-3">{meta.providerName} · {meta.model}</p>
        {/if}
      </div>
    </div>
  {/if}

  {#snippet footer()}
    {#if needsModelSetup}
      <button type="button" class="btn pointer-coarse:min-h-10" onclick={onclose}>关闭</button>
    {:else if draft.trim()}
      <button
        type="button"
        class="btn btn-quiet mr-auto gap-1.5 pointer-coarse:min-h-10"
        disabled={busy || publishing}
        onclick={() => void generate()}
      >
        {#if busy}<LoaderCircle size={14} class="animate-spin" />{:else}<RefreshCw size={14} />{/if}换一版
      </button>
      <button
        type="button"
        class="btn gap-1.5 pointer-coarse:min-h-10"
        disabled={publishing}
        onclick={() => void copyDraft()}
      >
        <Copy size={14} />复制内容
      </button>
      <button
        type="button"
        class="btn btn-primary gap-1.5 pointer-coarse:min-h-10"
        disabled={busy || publishing}
        data-testid="draft-reply-publish-btn"
        onclick={() => void publishDraft()}
      >
        {#if publishing}<LoaderCircle size={14} class="animate-spin" />{:else}<Send size={14} />{/if}{publishing ? '发表中…' : '直接发表'}
      </button>
    {:else}
      <button type="button" class="btn pointer-coarse:min-h-10" onclick={onclose}>关闭</button>
      <button
        type="button"
        class="btn btn-primary gap-1.5 pointer-coarse:min-h-10"
        disabled={busy}
        onclick={() => void generate()}
      >
        {#if busy}<LoaderCircle size={14} class="animate-spin" />{:else}<Sparkles size={14} />{/if}{busy ? '正在生成…' : '生成草稿'}
      </button>
    {/if}
  {/snippet}
</Modal>
