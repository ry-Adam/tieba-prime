<script lang="ts">
  import ArrowRight from 'lucide-svelte/icons/arrow-right';
  import Settings2 from 'lucide-svelte/icons/settings-2';
  import Sparkles from 'lucide-svelte/icons/sparkles';

  let {
    showSetupGuide,
    ideas,
    onPickIdea,
    onGotoModels,
  }: {
    showSetupGuide: boolean;
    ideas: string[];
    onPickIdea: (idea: string) => void;
    onGotoModels: () => void;
  } = $props();
</script>

{#if showSetupGuide}
  <div
    class="mt-6 rounded-2xl border border-line bg-raised p-4"
    data-testid="assistant-setup-guide"
  >
    <div class="flex items-start gap-3">
      <div class="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl bg-accent-soft text-accent-text">
        <Settings2 size={18} />
      </div>
      <div class="min-w-0 flex-1">
        <h3 class="text-sm font-semibold text-ink">尚未配置模型接口</h3>
        <p class="mt-1 text-xs leading-relaxed text-ink-2">
          连接模型接口后，即可总结长帖、用户分析或辅助审核。
        </p>
        <div class="mt-3 flex flex-wrap items-center gap-2">
          <button
            type="button"
            class="btn btn-primary h-8 px-3 text-xs"
            data-testid="assistant-goto-models"
            onclick={onGotoModels}
          >
            前往配置模型接口
            <ArrowRight size={13} />
          </button>
        </div>
      </div>
    </div>
  </div>
{:else}
  <div class="mt-8">
    <p class="text-sm text-ink-2">问我当前页面里的内容，或让我帮你查贴吧、看图审核。</p>
    <ul class="mt-4 flex flex-col gap-1.5">
      {#each ideas as idea (idea)}
        <li>
          <button
            type="button"
            class="flex w-full items-center gap-2 rounded-xl border border-line px-3 py-2.5 text-left text-sm transition-colors hover:border-line-strong hover:bg-hover"
            onclick={() => onPickIdea(idea)}
          >
            <Sparkles size={14} class="shrink-0 text-accent-text" />
            <span>{idea}</span>
          </button>
        </li>
      {/each}
    </ul>
  </div>
{/if}
