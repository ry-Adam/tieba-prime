<script lang="ts">
  import BookOpen from 'lucide-svelte/icons/book-open';
  import Brain from 'lucide-svelte/icons/brain';
  import History from 'lucide-svelte/icons/history';
  import SlidersHorizontal from 'lucide-svelte/icons/sliders-horizontal';
  import SquarePen from 'lucide-svelte/icons/square-pen';
  import Upload from 'lucide-svelte/icons/upload';
  import X from 'lucide-svelte/icons/x';
  import SearchableSelect from '../ai/SearchableSelect.svelte';
  import type { SearchableOption } from '../ai/rp-display';

  export type AssistantView = 'chat' | 'history' | 'memory' | 'rp';

  let {
    view,
    readOnly,
    rpLabel = '',
    toolsEnabled = true,
    characterOptions,
    characterId,
    characterSwitchDisabled = false,
    importingCharacter = false,
    onSelectCharacter,
    onImportCharacter,
    onToggleHistory,
    onToggleMemory,
    onToggleRp,
    onNewChat,
    onOpenSettings,
    onClose,
  }: {
    view: AssistantView;
    readOnly: boolean;
    rpLabel?: string;
    toolsEnabled?: boolean;
    characterOptions: SearchableOption[];
    characterId: string;
    characterSwitchDisabled?: boolean;
    importingCharacter?: boolean;
    onSelectCharacter: (id: string) => void;
    onImportCharacter?: () => void;
    onToggleHistory: () => void;
    onToggleMemory: () => void;
    onToggleRp: () => void;
    onNewChat: () => void;
    onOpenSettings: () => void;
    onClose: () => void;
  } = $props();
</script>

<header class="flex h-14 shrink-0 items-center gap-0.5 border-b border-line bg-surface px-2 sm:gap-1 sm:px-3">
  <h2 class="flex shrink-0 items-center gap-1.5 text-base font-semibold">
    <span class={view === 'chat' && characterOptions.length ? 'sr-only sm:not-sr-only' : ''}>助手</span>
    {#if readOnly}
      <span class="rounded-sm bg-sunken px-1.5 py-0.5 text-[10px] font-medium text-ink-3" title="只读安全模式">只读</span>
    {/if}
  </h2>
  <div class="mr-auto min-w-0 flex-1 sm:max-w-52">
    {#if view === 'chat' && characterOptions.length}
      <SearchableSelect
        options={characterOptions}
        value={characterId}
        placeholder="当前角色"
        searchPlaceholder="搜索角色…"
        compact
        shape="pill"
        disabled={characterSwitchDisabled}
        onchange={onSelectCharacter}
      >
        {#snippet footer(close)}
          <div class="flex items-center gap-1.5">
            {#if onImportCharacter}
              <button
                type="button"
                class="btn btn-primary h-8 flex-1 justify-center gap-1 px-2 text-xs"
                disabled={importingCharacter}
                onclick={() => {
                  close();
                  onImportCharacter();
                }}
              >
                <Upload size={13} />
                <span>{importingCharacter ? '导入中…' : '导入角色卡'}</span>
              </button>
            {/if}
            <button
              type="button"
              class="btn h-8 flex-1 justify-center gap-1 px-2 text-xs"
              onclick={() => {
                close();
                onToggleRp();
              }}
            >
              <BookOpen size={13} />
              <span>管理角色卡</span>
            </button>
          </div>
        {/snippet}
      </SearchableSelect>
    {/if}
  </div>
  <button
    type="button"
    class="btn btn-quiet btn-icon relative {view === 'rp' ? 'bg-accent-soft text-accent-text' : ''}"
    aria-label="角色卡、预设与世界书"
    title={rpLabel ? `${rpLabel}（工具${toolsEnabled ? '开' : '关'}）` : '角色卡 / 预设 / 世界书'}
    aria-pressed={view === 'rp'}
    data-testid="assistant-rp-btn"
    onclick={onToggleRp}
  >
    <BookOpen size={16} />
    <span
      class="absolute top-1 right-1 text-[9px] leading-none {toolsEnabled ? 'text-ok-text' : 'text-ink-3'}"
      aria-hidden="true"
    >●</span>
  </button>
  <button
    type="button"
    class="btn btn-quiet btn-icon {view === 'history' ? 'bg-accent-soft text-accent-text' : ''}"
    aria-label="历史对话"
    title="历史对话"
    aria-pressed={view === 'history'}
    data-testid="assistant-history-btn"
    onclick={onToggleHistory}
  ><History size={16} /></button>
  <button
    type="button"
    class="btn btn-quiet btn-icon {view === 'memory' ? 'bg-accent-soft text-accent-text' : ''}"
    aria-label="长期记忆与画像"
    title="长期记忆与画像"
    aria-pressed={view === 'memory'}
    data-testid="assistant-memory-btn"
    onclick={onToggleMemory}
  ><Brain size={16} /></button>
  <button
    type="button"
    class="btn btn-quiet btn-icon"
    aria-label="新对话"
    title="新对话"
    onclick={onNewChat}
  ><SquarePen size={16} /></button>
  <button
    type="button"
    class="btn btn-quiet btn-icon"
    aria-label="助手设置"
    title="助手设置"
    onclick={onOpenSettings}
  ><SlidersHorizontal size={16} /></button>
  <button type="button" class="btn btn-quiet btn-icon" aria-label="关闭" onclick={onClose}><X size={18} /></button>
</header>
