<script lang="ts">
  import Check from 'lucide-svelte/icons/check';
  import Loader2 from 'lucide-svelte/icons/loader-2';
  import MessageSquare from 'lucide-svelte/icons/message-square';
  import Pencil from 'lucide-svelte/icons/pencil';
  import Plus from 'lucide-svelte/icons/plus';
  import Search from 'lucide-svelte/icons/search';
  import Trash2 from 'lucide-svelte/icons/trash-2';
  import X from 'lucide-svelte/icons/x';
  import { assistant } from '$lib/stores/assistant.svelte';
  import type { AssistantSessionSummary } from '$lib/types';
  import { uniqueKey } from '$lib/utils/dedupe';
  import { timeAgo, toDate } from '$lib/utils/format';

  let {
    onSelectSession,
    onNewChat,
  }: {
    onSelectSession: (sessionId: string) => void;
    onNewChat: () => void;
  } = $props();

  let historySearch = $state('');
  let editingSessionId = $state<string | null>(null);
  let editingSessionTitle = $state('');
  let confirmingDeleteSessionId = $state<string | null>(null);

  function groupSessionsByBucket(
    list: AssistantSessionSummary[],
  ): Array<{ label: string; items: AssistantSessionSummary[] }> {
    // eslint-disable-next-line svelte/prefer-svelte-reactivity -- local temporary Date inside pure bucketing helper
    const startOfToday = new Date();
    startOfToday.setHours(0, 0, 0, 0);
    const todayMs = startOfToday.getTime();
    const yesterdayMs = todayMs - 86_400_000;
    const weekMs = todayMs - 6 * 86_400_000;

    const buckets: Array<{ label: string; items: AssistantSessionSummary[] }> = [
      { label: '今天', items: [] },
      { label: '昨天', items: [] },
      { label: '近 7 天', items: [] },
      { label: '更早', items: [] },
    ];
    for (const s of list) {
      const ts = toDate(s.updated_at)?.getTime() ?? 0;
      if (ts >= todayMs) buckets[0].items.push(s);
      else if (ts >= yesterdayMs) buckets[1].items.push(s);
      else if (ts >= weekMs) buckets[2].items.push(s);
      else buckets[3].items.push(s);
    }
    return buckets.filter((b) => b.items.length > 0);
  }

  const filteredSessions = $derived.by(() => {
    const q = historySearch.trim().toLowerCase();
    if (!q) return assistant.sessions;
    return assistant.sessions.filter(
      (s) =>
        (s.title || '').toLowerCase().includes(q) ||
        (s.preview || '').toLowerCase().includes(q),
    );
  });

  const groupedSessions = $derived(groupSessionsByBucket(filteredSessions));

  function startEditSession(sessionId: string, currentTitle: string) {
    editingSessionId = sessionId;
    editingSessionTitle = currentTitle;
    confirmingDeleteSessionId = null;
  }

  async function saveEditSession(sessionId: string) {
    if (await assistant.renameSession(sessionId, editingSessionTitle)) {
      editingSessionId = null;
      editingSessionTitle = '';
    }
  }
</script>

<div class="scroll-y min-h-0 flex-1 px-4 py-3" data-testid="assistant-history-panel">
  <div class="mb-3 flex items-center gap-2">
    <div class="relative min-w-0 flex-1">
      <Search size={14} class="pointer-events-none absolute top-1/2 left-2.5 -translate-y-1/2 text-ink-3" />
      <input
        type="text"
        class="field h-9 w-full pl-8 pr-3 text-xs"
        placeholder="搜索历史对话..."
        bind:value={historySearch}
      />
    </div>
    <button
      type="button"
      class="btn btn-primary h-9 shrink-0 px-3 text-xs"
      onclick={onNewChat}
    >
      <Plus size={14} />新对话
    </button>
  </div>

  {#if assistant.sessionsLoading && !assistant.sessions.length}
    <div class="flex items-center justify-center py-12 text-xs text-ink-3">
      <Loader2 size={14} class="mr-1.5 animate-spin" />正在加载历史对话...
    </div>
  {:else if !filteredSessions.length}
    <div class="rounded-xl border border-dashed border-line px-4 py-10 text-center">
      <MessageSquare size={22} class="mx-auto text-ink-3" />
      <p class="mt-2 text-sm text-ink-2">
        {historySearch.trim() ? '未找到匹配的对话' : '暂无历史对话'}
      </p>
      <p class="mt-1 text-xs text-ink-3">开始提问后，会话将自动保存在本地数据库。</p>
    </div>
  {:else}
    <div class="space-y-4">
      {#each groupedSessions as group, __gi (uniqueKey(group.label, __gi))}
        <section>
          <h3 class="mb-1.5 px-1 text-[11px] font-medium tracking-wide text-ink-3">{group.label}</h3>
          <ul class="space-y-1">
            {#each group.items as item, __i (uniqueKey(item.session_id, __i))}
              {const isActive = $derived(item.session_id === assistant.sessionId)}
              {const isEditing = $derived(editingSessionId === item.session_id)}
              {const isConfirmingDel = $derived(confirmingDeleteSessionId === item.session_id)}
              <li
                class="group rounded-xl border px-3 py-2 transition {isActive
                  ? 'border-accent/40 bg-accent-soft/50'
                  : 'border-line bg-raised hover:border-line-strong hover:bg-hover'}"
              >
                {#if isEditing}
                  <form
                    class="flex items-center gap-1.5"
                    onsubmit={(e) => {
                      e.preventDefault();
                      void saveEditSession(item.session_id);
                    }}
                  >
                    <input
                      type="text"
                      class="field h-8 min-w-0 flex-1 px-2 text-xs"
                      bind:value={editingSessionTitle}
                      maxlength="80"
                      onkeydown={(e) => {
                        if (e.key === 'Escape') {
                          e.stopPropagation();
                          e.preventDefault();
                          editingSessionId = null;
                        }
                      }}
                    />
                    <button type="submit" class="btn btn-quiet btn-icon h-7 w-7 rounded-full text-accent-text max-md:size-9 pointer-coarse:size-9" aria-label="保存标题">
                      <Check size={14} />
                    </button>
                    <button
                      type="button"
                      class="btn btn-quiet btn-icon h-7 w-7 rounded-full text-ink-3 max-md:size-9 pointer-coarse:size-9"
                      aria-label="取消重命名"
                      onclick={() => (editingSessionId = null)}
                    >
                      <X size={14} />
                    </button>
                  </form>
                {:else}
                  <div class="flex items-start gap-2">
                    <button
                      type="button"
                      class="min-w-0 flex-1 text-left"
                      onclick={() => onSelectSession(item.session_id)}
                    >
                      <div class="flex items-center gap-1.5">
                        <span class="truncate text-sm font-medium text-ink">
                          {item.title || '新对话'}
                        </span>
                        {#if isActive}
                          <span class="shrink-0 rounded-sm bg-accent-soft px-1.5 py-0.5 text-[10px] font-medium text-accent-text">当前</span>
                        {/if}
                      </div>
                      {#if item.preview}
                        <p class="mt-0.5 line-clamp-1 text-xs text-ink-2">{item.preview}</p>
                      {/if}
                      <p class="mt-1 text-[11px] text-ink-3">
                        {item.message_count} 条消息 · {timeAgo(item.updated_at)}
                      </p>
                    </button>
                    <div class="flex shrink-0 items-center gap-0.5">
                      {#if isConfirmingDel}
                        <button
                          type="button"
                          class="rounded-md bg-danger px-2 py-0.5 text-[11px] font-medium text-white hover:opacity-90"
                          onclick={async () => {
                            await assistant.deleteSession(item.session_id);
                            confirmingDeleteSessionId = null;
                          }}
                        >删除</button>
                        <button
                          type="button"
                          class="rounded-md px-1.5 py-0.5 text-[11px] text-ink-3 hover:bg-sunken"
                          onclick={() => (confirmingDeleteSessionId = null)}
                        >取消</button>
                      {:else}
                        <button
                          type="button"
                          class="btn btn-quiet btn-icon h-7 w-7 rounded-full text-ink-3 hover:text-ink max-md:size-9 pointer-coarse:size-9"
                          aria-label="重命名对话"
                          title="重命名"
                          onclick={() => startEditSession(item.session_id, item.title || '')}
                        >
                          <Pencil size={13} />
                        </button>
                        <button
                          type="button"
                          class="btn btn-quiet btn-icon h-7 w-7 rounded-full text-ink-3 hover:text-danger-text max-md:size-9 pointer-coarse:size-9"
                          aria-label="删除对话"
                          title="删除"
                          onclick={() => (confirmingDeleteSessionId = item.session_id)}
                        >
                          <Trash2 size={13} />
                        </button>
                      {/if}
                    </div>
                  </div>
                {/if}
              </li>
            {/each}
          </ul>
        </section>
      {/each}
    </div>
  {/if}
</div>
