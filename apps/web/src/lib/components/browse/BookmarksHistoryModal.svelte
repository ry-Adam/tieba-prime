<script lang="ts">
  import Bookmark from 'lucide-svelte/icons/bookmark';
  import { uniqueKey } from '$lib/utils/dedupe';
  import History from 'lucide-svelte/icons/history';
  import Trash2 from 'lucide-svelte/icons/trash-2';
  import { api, errorText } from '$lib/api';
  import LazyView from '$lib/components/shell/LazyView.svelte';
  import Modal from '$lib/components/ui/Modal.svelte';
  import Segmented from '$lib/components/ui/Segmented.svelte';
  import State from '$lib/components/ui/State.svelte';
  import { browse } from '$lib/stores/browse.svelte';
  import { swrCache } from '$lib/stores/swr-cache';
  import { ui } from '$lib/stores/ui.svelte';
  import { workspace } from '$lib/stores/workspace.svelte';
  import type { BookmarkItem, ReadHistoryItem } from '$lib/types';
  import { forumTitle, timeAgo } from '$lib/utils/format';

  type LibraryTab = 'bookmarks' | 'history' | 'archives' | 'maintenance';

  let { initialTab = 'bookmarks', onclose }: { initialTab?: LibraryTab; onclose: () => void } = $props();

  const loadOfflineArchivesPane = () => import('$lib/components/browse/OfflineArchivesPane.svelte');
  const loadThreadBumpListPane = () => import('$lib/components/browse/ThreadBumpListPane.svelte');

  // svelte-ignore state_referenced_locally
  let tab = $state<LibraryTab>(initialTab);
  let bookmarks = $state<BookmarkItem[]>([]);
  let history = $state<ReadHistoryItem[]>([]);
  let loading = $state(true);

  async function load() {
    loading = true;
    try {
      const [b, h] = await Promise.all([api.bookmarks(), api.readHistory(100)]);
      bookmarks = b;
      history = h;
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    void load();
  });

  async function removeBookmark(tid: number) {
    try {
      await api.deleteBookmark(tid);
      bookmarks = bookmarks.filter((b) => b.tid !== tid);
      ui.toast('已取消收藏', 'success');
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    }
  }

  async function clearHistory() {
    const { ok } = await ui.ask({
      title: '清空浏览足迹？',
      body: '只会清理本机保存的阅读记录，不影响贴吧里的任何数据。',
      okLabel: '清空',
      danger: true,
    });
    if (!ok) return;
    try {
      await api.clearReadHistory();
      browse.clearRecent();
      history = [];
      ui.toast('浏览足迹已清空', 'success');
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    }
  }

  function openBookmark(b: BookmarkItem) {
    swrCache.seedThreadPreview({
      tid: b.tid,
      fid: b.fid || undefined,
      fname: b.fname || undefined,
      title: b.title || undefined,
      author_name: b.author_name || undefined,
    });
    onclose();
    workspace.openThread({
      tid: b.tid,
      fid: b.fid,
      title: b.title,
      floor: b.last_floor > 1 ? b.last_floor : undefined,
    });
  }

  function openHistory(h: ReadHistoryItem) {
    swrCache.seedThreadPreview({
      tid: h.tid,
      fid: h.fid || undefined,
      fname: h.fname || undefined,
      title: h.title || undefined,
      author_name: h.author_name || undefined,
    });
    onclose();
    workspace.openThread({
      tid: h.tid,
      fid: h.fid,
      title: h.title,
    });
  }
</script>

<Modal title="收藏与足迹" width={600} {onclose}>
  <div class="mb-3 flex flex-wrap items-center justify-between gap-2">
    <div class="no-bar max-w-full overflow-x-auto">
      <Segmented
        bind:value={tab}
        label="查看内容"
        options={[
          { value: 'bookmarks', label: `收藏 (${bookmarks.length})` },
          { value: 'history', label: `足迹 (${history.length})` },
          { value: 'archives', label: '离线存档' },
          { value: 'maintenance', label: '维护计划' },
        ]}
      />
    </div>
    {#if tab === 'history' && history.length}
      <button type="button" class="btn btn-quiet h-8 gap-1 px-2.5 text-xs text-danger-text pointer-coarse:min-h-10" onclick={() => void clearHistory()}>
        <Trash2 size={13} />清空足迹
      </button>
    {/if}
  </div>

  {#if tab === 'archives'}
    <LazyView loader={loadOfflineArchivesPane} props={{ onnavigate: onclose }} />
  {:else if tab === 'maintenance'}
    <LazyView loader={loadThreadBumpListPane} props={{ onnavigate: onclose }} />
  {:else if loading}
    <State compact loading text="正在加载…" />
  {:else if tab === 'bookmarks'}
    {#if bookmarks.length}
      <ul class="card max-h-96 divide-y divide-line overflow-y-auto">
        {#each bookmarks as item, __i (uniqueKey(item.tid, __i))}
          <li class="flex items-center gap-2 px-3 py-2.5">
            <button type="button" class="min-w-0 flex-1 text-left" onclick={() => openBookmark(item)}>
              <span class="block truncate text-sm font-medium text-ink">{item.title}</span>
              <span class="block truncate text-xs text-ink-3">
                {forumTitle(item.fname)} · {item.last_floor > 1 ? `上次读到第 ${item.last_floor} 楼` : '尚未记录楼层'}
              </span>
            </button>
            <button
              type="button"
              class="btn btn-quiet btn-icon size-8 text-ink-3 hover:text-danger-text"
              aria-label="取消收藏"
              title="取消收藏"
              onclick={() => void removeBookmark(item.tid)}
            >
              <Bookmark size={14} class="fill-current" />
            </button>
          </li>
        {/each}
      </ul>
    {:else}
      <p class="py-10 text-center text-xs text-ink-3">暂无收藏</p>
    {/if}
  {:else if history.length}
    <ul class="card max-h-96 divide-y divide-line overflow-y-auto">
      {#each history as item, __i (uniqueKey(item.tid, __i))}
        <li class="px-3 py-2.5">
          <button type="button" class="flex w-full items-center gap-2 text-left" onclick={() => openHistory(item)}>
            <History size={14} class="shrink-0 text-ink-3" />
            <span class="min-w-0 flex-1">
              <span class="block truncate text-sm text-ink">{item.title}</span>
              <span class="block truncate text-xs text-ink-3">
                {forumTitle(item.fname)} · {timeAgo(Math.floor(Date.parse(item.viewed_at) / 1000) || Math.floor(Date.now() / 1000))}
              </span>
            </span>
          </button>
        </li>
      {/each}
    </ul>
  {:else}
    <p class="py-10 text-center text-xs text-ink-3">暂无浏览历史</p>
  {/if}

  {#snippet footer()}
    <button type="button" class="btn" onclick={onclose}>关闭</button>
  {/snippet}
</Modal>
