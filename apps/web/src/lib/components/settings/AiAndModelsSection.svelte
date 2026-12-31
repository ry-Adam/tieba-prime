<script lang="ts">
  import { tick } from 'svelte';
  import AssistantSection from './AssistantSection.svelte';
  import ModelsSection from './ModelsSection.svelte';

  let { focusSection = null }: { focusSection?: 'models' | 'assistant' | null } = $props();

  let activeAnchor = $state<'models' | 'assistant'>('models');
  let modelsEl = $state<HTMLElement>();
  let assistantEl = $state<HTMLElement>();

  function jumpTo(target: 'models' | 'assistant', behavior: ScrollBehavior = 'smooth') {
    activeAnchor = target;
    const el = target === 'models' ? modelsEl : assistantEl;
    el?.scrollIntoView({ behavior, block: 'start' });
  }

  $effect(() => {
    if (!focusSection) return;
    activeAnchor = focusSection;
    if (focusSection === 'assistant') {
      void tick().then(() => {
        assistantEl?.scrollIntoView({ behavior: 'smooth', block: 'start' });
      });
    } else if (focusSection === 'models') {
      void tick().then(() => {
        modelsEl?.scrollIntoView({ behavior: 'smooth', block: 'start' });
      });
    }
  });
</script>

<div class="mb-6 flex flex-wrap items-start justify-between gap-3">
  <div class="min-w-0">
    <h2 class="text-xl font-semibold text-ink">AI 助手与模型</h2>
  </div>
  <div
    class="inline-flex shrink-0 items-center gap-1 rounded-full border border-line bg-sunken/70 p-0.5"
    role="navigation"
    aria-label="快捷定位"
  >
    <button
      type="button"
      class="rounded-full px-3 py-1 text-xs font-medium transition-colors max-md:min-h-9 pointer-coarse:min-h-9 {activeAnchor === 'models'
        ? 'bg-raised text-ink shadow-[0_1px_2px_rgb(0_0_0/.08)]'
        : 'text-ink-2 hover:text-ink'}"
      aria-pressed={activeAnchor === 'models'}
      onclick={() => jumpTo('models')}
    >
      模型服务
    </button>
    <button
      type="button"
      class="rounded-full px-3 py-1 text-xs font-medium transition-colors max-md:min-h-9 pointer-coarse:min-h-9 {activeAnchor === 'assistant'
        ? 'bg-raised text-ink shadow-[0_1px_2px_rgb(0_0_0/.08)]'
        : 'text-ink-2 hover:text-ink'}"
      aria-pressed={activeAnchor === 'assistant'}
      onclick={() => jumpTo('assistant')}
    >
      助手权限
    </button>
  </div>
</div>

<div bind:this={modelsEl} class="scroll-mt-16">
  <ModelsSection />
</div>

<div class="my-8 border-t border-line" aria-hidden="true"></div>

<div bind:this={assistantEl} class="scroll-mt-16">
  <AssistantSection />
</div>
