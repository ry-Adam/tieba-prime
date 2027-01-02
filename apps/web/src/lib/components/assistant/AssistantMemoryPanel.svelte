<script lang="ts">
  import Select from '$lib/components/ui/Select.svelte';
  import Brain from 'lucide-svelte/icons/brain';
  import Loader2 from 'lucide-svelte/icons/loader-2';
  import Pencil from 'lucide-svelte/icons/pencil';
  import Plus from 'lucide-svelte/icons/plus';
  import RefreshCw from 'lucide-svelte/icons/refresh-cw';
  import Trash2 from 'lucide-svelte/icons/trash-2';
  import { assistant } from '$lib/stores/assistant.svelte';
  import { data } from '$lib/stores/data.svelte';
  import type { AssistantMemoryCategory } from '$lib/types';
  import { uniqueKey } from '$lib/utils/dedupe';
  import { timeAgo } from '$lib/utils/format';

  const MEMORY_CATEGORY_LABELS: Record<AssistantMemoryCategory, string> = {
    preference: '偏好',
    identity: '身份',
    workflow: '流程',
    fact: '事实',
  };

  let newMemoryCategory = $state<AssistantMemoryCategory>('preference');
  let newMemoryContent = $state('');
  let editingProfile = $state(false);
  let profileDraft = $state('');
  let confirmingDeleteMemoryId = $state<string | null>(null);

  const memConfig = $derived(assistant.assistantConfig ?? data.assistant.value);

  async function saveNewMemory() {
    const content = newMemoryContent.trim();
    if (!content) return;
    if (await assistant.addMemory(newMemoryCategory, content)) {
      newMemoryContent = '';
    }
  }
</script>

<div class="scroll-y min-h-0 flex-1 space-y-4 px-4 py-3" data-testid="assistant-memory-panel">
  <!-- 记忆开关 -->
  <section class="rounded-xl border border-line bg-raised p-3">
    <h3 class="text-xs font-semibold text-ink">记忆与召回设置</h3>
    <div class="mt-2.5 space-y-2">
      {#if memConfig}
        {const memoryEnabled = $derived(memConfig.memory_enabled !== false)}
        {const recallEnabled = $derived(memConfig.cross_chat_recall_enabled !== false)}
        <label class="flex cursor-pointer items-center justify-between gap-3 text-xs">
          <span class="text-ink-2">启用长期记忆（自动引用以下条目与画像）</span>
          <button
            type="button"
            role="switch"
            aria-checked={memoryEnabled}
            aria-label="启用长期记忆"
            class="relative inline-flex h-5 w-9 shrink-0 items-center rounded-full transition after:absolute after:-inset-2 {memoryEnabled ? 'bg-accent' : 'bg-line-strong'}"
            disabled={assistant.memorySettingsBusy}
            onclick={() => void assistant.updateMemorySettings({ memory_enabled: !memoryEnabled })}
          >
            <span class="inline-block h-4 w-4 rounded-full bg-white shadow-sm transition-transform {memoryEnabled ? 'translate-x-4.5' : 'translate-x-0.5'}"></span>
          </button>
        </label>
        <label class="flex cursor-pointer items-center justify-between gap-3 text-xs">
          <span class="text-ink-2">启用跨会话召回（参考近期历史对话）</span>
          <button
            type="button"
            role="switch"
            aria-checked={recallEnabled}
            aria-label="启用跨会话召回"
            class="relative inline-flex h-5 w-9 shrink-0 items-center rounded-full transition after:absolute after:-inset-2 {recallEnabled ? 'bg-accent' : 'bg-line-strong'}"
            disabled={assistant.memorySettingsBusy}
            onclick={() => void assistant.updateMemorySettings({ cross_chat_recall_enabled: !recallEnabled })}
          >
            <span class="inline-block h-4 w-4 rounded-full bg-white shadow-sm transition-transform {recallEnabled ? 'translate-x-4.5' : 'translate-x-0.5'}"></span>
          </button>
        </label>
      {:else}
        <p class="text-xs text-ink-3">正在加载设置…</p>
      {/if}
    </div>
  </section>

  <!-- 助手侧用户画像 -->
  <section class="rounded-xl border border-line bg-raised p-3">
    <div class="flex items-center justify-between gap-2">
      <div>
        <h3 class="text-xs font-semibold text-ink">用户画像</h3>
        {#if assistant.userProfile?.updated_at}
          <p class="text-[11px] text-ink-3">更新于 {timeAgo(assistant.userProfile.updated_at)}</p>
        {/if}
      </div>
      <div class="flex items-center gap-1">
        {#if !editingProfile}
          <button
            type="button"
            class="btn btn-quiet h-7 px-2 text-xs max-md:h-9 pointer-coarse:h-9"
            onclick={() => {
              profileDraft = assistant.userProfile?.summary ?? '';
              editingProfile = true;
            }}
          ><Pencil size={12} />编辑</button>
        {/if}
        <button
          type="button"
          class="btn h-7 px-2 text-xs max-md:h-9 pointer-coarse:h-9"
          disabled={assistant.profileRebuilding}
          onclick={() => void assistant.rebuildUserProfile()}
        >
          {#if assistant.profileRebuilding}
            <Loader2 size={12} class="animate-spin" />生成中
          {:else}
            <RefreshCw size={12} />重建画像
          {/if}
        </button>
      </div>
    </div>

    {#if editingProfile}
      <form
        class="mt-2.5 space-y-2"
        onsubmit={async (e) => {
          e.preventDefault();
          if (await assistant.saveUserProfile(profileDraft)) editingProfile = false;
        }}
      >
        <textarea
          class="field min-h-24 w-full p-2 text-xs leading-relaxed"
          placeholder="描述你的管理偏好、常驻贴吧或工作习惯..."
          bind:value={profileDraft}
        ></textarea>
        <div class="flex justify-end gap-1.5">
          <button type="button" class="btn btn-quiet h-7 px-2.5 text-xs max-md:h-9 pointer-coarse:h-9" onclick={() => (editingProfile = false)}>取消</button>
          <button type="submit" class="btn btn-primary h-7 px-3 text-xs max-md:h-9 pointer-coarse:h-9">保存</button>
        </div>
      </form>
    {:else if assistant.userProfile?.summary}
      <p class="mt-2 whitespace-pre-wrap text-xs leading-relaxed text-ink-2">{assistant.userProfile.summary}</p>
    {:else}
      <p class="mt-2 text-xs text-ink-3">尚未生成画像。你可以点击「重建画像」由助手根据记忆与近期对话总结，或手动编辑。</p>
    {/if}
  </section>

  <!-- 长期记忆条目 -->
  <section class="space-y-2.5">
    <h3 class="px-0.5 text-xs font-semibold text-ink">长期记忆条目（{assistant.memories.length}）</h3>

    <form
      class="flex flex-col gap-2 rounded-xl border border-line bg-raised p-3"
      onsubmit={(e) => {
        e.preventDefault();
        void saveNewMemory();
      }}
    >
      <div class="flex flex-col gap-2 sm:flex-row sm:items-center">
        <input
          type="text"
          class="field h-9 w-full min-w-0 px-2.5 text-xs sm:h-8 sm:flex-1"
          placeholder="添加长期记忆（如：回复先给结论）"
          bind:value={newMemoryContent}
        />
        <div class="flex shrink-0 items-center justify-between gap-2 sm:contents">
          <Select
            class="h-9 w-28 shrink-0 px-2 text-xs sm:h-8"
            ariaLabel="记忆分类"
            title="记忆分类"
            bind:value={newMemoryCategory}
            options={[{ value: 'preference', label: '偏好' }, { value: 'identity', label: '身份' }, { value: 'workflow', label: '流程' }, { value: 'fact', label: '事实' }]}
          />
          <button type="submit" class="btn btn-primary h-9 shrink-0 px-3 text-xs sm:h-8 sm:px-2.5" disabled={!newMemoryContent.trim()}>
            <Plus size={13} />添加
          </button>
        </div>
      </div>
    </form>

    {#if assistant.memoriesLoading && !assistant.memories.length}
      <div class="flex items-center justify-center py-8 text-xs text-ink-3">
        <Loader2 size={14} class="mr-1.5 animate-spin" />正在加载记忆…
      </div>
    {:else if !assistant.memories.length}
      <div class="rounded-xl border border-dashed border-line px-4 py-8 text-center">
        <Brain size={20} class="mx-auto text-ink-3" />
        <p class="mt-2 text-xs text-ink-2">暂无长期记忆</p>
        <p class="mt-1 text-[11px] text-ink-3">你可以手动记录吧务偏好或常用流程，助手将在后续对话中参考。</p>
      </div>
    {:else}
      <ul class="space-y-1.5">
        {#each assistant.memories as mem, __i (uniqueKey(mem.id, __i))}
          {const isConfirmingDel = $derived(confirmingDeleteMemoryId === mem.id)}
          {const busy = $derived(assistant.isMemoryBusy(mem.id))}
          <li class="rounded-xl border border-line bg-raised px-3 py-2.5 {mem.enabled ? '' : 'opacity-60'}">
            <div class="flex items-start gap-2">
              <span class="mt-0.5 shrink-0 rounded-sm bg-accent-soft px-1.5 py-0.5 text-[10px] font-medium text-accent-text">
                {MEMORY_CATEGORY_LABELS[mem.category] ?? mem.category}
              </span>
              <p class="min-w-0 flex-1 text-xs leading-relaxed text-ink">{mem.content}</p>
            </div>
            <div class="mt-2 flex items-center justify-between gap-2 text-[11px] text-ink-3">
              <span>{mem.source_session_id ? '来自对话' : '手动添加'} · {timeAgo(mem.updated_at)}</span>
              <div class="flex items-center gap-1.5">
                <button
                  type="button"
                  class="rounded-sm px-1.5 py-0.5 text-[11px] hover:bg-sunken disabled:opacity-40 max-md:min-h-9 max-md:px-2.5 pointer-coarse:min-h-9 pointer-coarse:px-2.5 {mem.enabled ? 'text-accent-text' : 'text-ink-3'}"
                  disabled={busy}
                  onclick={() => void assistant.toggleMemory(mem.id, !mem.enabled)}
                >
                  {mem.enabled ? '已启用' : '已停用'}
                </button>
                {#if isConfirmingDel}
                  <button
                    type="button"
                    class="rounded-sm bg-danger px-2 py-0.5 text-[11px] font-medium text-white disabled:opacity-40 max-md:min-h-9 max-md:px-2.5 pointer-coarse:min-h-9 pointer-coarse:px-2.5"
                    disabled={busy}
                    onclick={async () => {
                      await assistant.removeMemory(mem.id);
                      confirmingDeleteMemoryId = null;
                    }}
                  >删除</button>
                  <button
                    type="button"
                    class="rounded-sm px-1.5 py-0.5 text-[11px] text-ink-3 hover:bg-sunken max-md:min-h-9 max-md:px-2.5 pointer-coarse:min-h-9 pointer-coarse:px-2.5"
                    onclick={() => (confirmingDeleteMemoryId = null)}
                  >取消</button>
                {:else}
                  <button
                    type="button"
                    class="btn btn-quiet btn-icon h-6 w-6 rounded-full text-ink-3 hover:text-danger-text max-md:size-9 pointer-coarse:size-9"
                    aria-label="删除记忆"
                    disabled={busy}
                    onclick={() => (confirmingDeleteMemoryId = mem.id)}
                  >
                    <Trash2 size={12} />
                  </button>
                {/if}
              </div>
            </div>
          </li>
        {/each}
      </ul>
    {/if}
  </section>
</div>
