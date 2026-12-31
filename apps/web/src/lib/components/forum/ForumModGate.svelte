<script lang="ts">
  import LoaderCircle from 'lucide-svelte/icons/loader-circle';
  import ShieldAlert from 'lucide-svelte/icons/shield-alert';

  interface Props {
    status: 'checking' | 'denied' | 'unverified';
    error?: string | null;
    onRetry: () => void;
    onBackToFeed: () => void;
  }

  let { status, error = null, onRetry, onBackToFeed }: Props = $props();
</script>

{#if status === 'checking'}
  <div class="flex min-h-[260px] flex-col items-center justify-center gap-3 px-6 py-16 text-center text-ink-2" data-testid="forum-mod-checking">
    <LoaderCircle size={22} class="animate-spin text-accent-text" />
    <p class="text-sm font-medium text-ink">正在核验吧务权限…</p>
    <p class="max-w-sm text-xs text-ink-3">同步本吧管理资格后将自动展示吧务功能，你也可以先切回看贴。</p>
    <button type="button" class="btn mt-1 h-8 px-3.5 text-xs" onclick={onBackToFeed}>返回看贴</button>
  </div>
{:else if status === 'denied'}
  <div class="flex min-h-[260px] flex-col items-center justify-center gap-3 px-6 py-14 text-center" data-testid="forum-mod-denied">
    <ShieldAlert size={24} class="text-ink-3" />
    <p class="text-sm font-medium text-ink">你当前不是该吧吧务，无法查看此管理页面</p>
    <p class="max-w-sm text-xs leading-relaxed text-ink-3">
      {error || '仅已核验为本吧吧务的账号可访问关键词、操作记录、自动巡检与更多管理功能。'}
    </p>
    <div class="mt-1 flex items-center gap-2">
      <button type="button" class="btn btn-primary h-8 px-3.5 text-xs" onclick={onBackToFeed}>返回看贴</button>
      <button type="button" class="btn h-8 px-3.5 text-xs" onclick={onRetry}>重新核验</button>
    </div>
  </div>
{:else}
  <div class="flex min-h-[260px] flex-col items-center justify-center gap-3 px-6 py-14 text-center" data-testid="forum-mod-unverified">
    <ShieldAlert size={24} class="text-ink-3" />
    <p class="text-sm font-medium text-ink">暂时无法确认该吧吧务权限</p>
    <p class="max-w-sm text-xs leading-relaxed text-ink-3">
      {error || '请稍后重试核验，或先查看该吧帖子。'}
    </p>
    <div class="mt-1 flex items-center gap-2">
      <button type="button" class="btn btn-primary h-8 px-3.5 text-xs" onclick={onRetry}>重新核验</button>
      <button type="button" class="btn h-8 px-3.5 text-xs" onclick={onBackToFeed}>返回看贴</button>
    </div>
  </div>
{/if}
