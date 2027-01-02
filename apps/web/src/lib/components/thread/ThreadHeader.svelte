<script lang="ts">
  import ArrowLeft from 'lucide-svelte/icons/arrow-left';
  import ChevronRight from 'lucide-svelte/icons/chevron-right';
  import Ellipsis from 'lucide-svelte/icons/ellipsis';
  import Search from 'lucide-svelte/icons/search';
  import Sparkles from 'lucide-svelte/icons/sparkles';
  import X from 'lucide-svelte/icons/x';
  import Avatar from '$lib/components/ui/Avatar.svelte';
  import Segmented from '$lib/components/ui/Segmented.svelte';
  import { readingPrefs, UI_SCALES } from '$lib/stores/prefs.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import { workspace } from '$lib/stores/workspace.svelte';
  import { forumTitle } from '$lib/utils/format';
  import { isImeComposing } from '$lib/utils/keyboard';
  import { parseFloorQuery } from './thread-helpers';

  interface Props {
    active: boolean;
    headerFid: number;
    headerFname: string;
    forumAvatar: string;
    title: string;
    readingMenuOpen: boolean;
    readingMenuEl?: HTMLElement;
    searchOpen: boolean;
    hasDetail: boolean;
    searchQuery: string;
    searchInput?: HTMLInputElement;
    matchCount: number;
    onOpenHeaderForum: () => void;
    onOpenMoreMenu: (event: MouseEvent) => void;
    onSearchQueryChange: (value: string) => void;
    onSearchInput: () => void;
    onJumpFloor: (floor: number) => void;
    onCloseSearch: () => void;
  }

  let {
    active,
    headerFid,
    headerFname,
    forumAvatar,
    title,
    readingMenuOpen,
    readingMenuEl = $bindable(),
    searchOpen,
    hasDetail,
    searchQuery,
    searchInput = $bindable(),
    matchCount,
    onOpenHeaderForum,
    onOpenMoreMenu,
    onSearchQueryChange,
    onSearchInput,
    onJumpFloor,
    onCloseSearch,
  }: Props = $props();
</script>

<!-- 帖子页顶栏：手机上接管通用顶栏，只留返回、本吧、助手和「更多」 -->
{#if !ui.mobile || active}
  <header class="relative z-30 shrink-0 border-b border-line bg-panel px-2 pt-[env(safe-area-inset-top,0px)] pr-[max(0.5rem,env(safe-area-inset-right,0px))] pl-[max(0.5rem,env(safe-area-inset-left,0px))] md:px-4">
    <div
      class="relative mx-auto flex h-12 items-center gap-1 md:h-11 {readingPrefs.threadWidthClass} max-md:max-w-none"
    >
      {#if ui.mobile}
        <button
          type="button"
          class="btn btn-quiet btn-icon size-10"
          data-testid="mobile-back-btn"
          aria-label="返回上一页"
          onclick={() => workspace.back()}
        >
          <ArrowLeft size={19} />
        </button>
        <div class="flex min-w-0 flex-1 items-center">
          {#if headerFname && headerFid}
            <button
              type="button"
              class="inline-flex min-h-8 max-w-full items-center gap-1.5 rounded-full border border-line bg-sunken/70 py-0.5 pr-2 pl-1 text-xs font-medium text-ink transition-colors hover:bg-hover max-md:min-h-9 pointer-coarse:min-h-9"
              onclick={onOpenHeaderForum}
            >
              <Avatar src={forumAvatar} name={forumTitle(headerFname)} size={18} seed={headerFname} />
              <span class="truncate">{forumTitle(headerFname)}</span>
              <ChevronRight size={12} class="shrink-0 text-ink-3" />
            </button>
          {/if}
        </div>
        <button
          type="button"
          class="btn btn-quiet btn-icon size-10 {ui.assistantOpen ? 'text-accent-text' : ''}"
          aria-label="打开助手"
          onclick={() => {
            ui.assistantOpen = true;
          }}
        >
          <Sparkles size={19} />
        </button>
      {:else}
        <span class="min-w-0 flex-1 truncate px-1 text-sm font-medium text-ink-2">{title}</span>
      {/if}
      <button
        type="button"
        class="btn btn-quiet btn-icon pointer-coarse:size-10"
        aria-label="更多操作"
        title="更多操作"
        onclick={onOpenMoreMenu}
      >
        <Ellipsis size={18} />
      </button>
      {#if readingMenuOpen}
        <div
          bind:this={readingMenuEl}
          class="absolute top-full right-0 z-30 mt-1 max-h-[70dvh] w-[300px] max-w-[calc(100vw-16px)] overflow-y-auto rounded-xl border border-line bg-panel p-3.5 shadow-pop"
          role="dialog"
          aria-label="阅读设置"
          data-testid="reading-prefs-popover"
        >
          <div class="space-y-3 text-xs">
            <div class="flex items-center justify-between gap-2">
              <span class="shrink-0 text-ink-2">界面缩放</span>
              <div class="flex items-center gap-1">
                <button
                  type="button"
                  class="btn h-7 w-7 p-0 text-sm"
                  aria-label="缩小界面"
                  disabled={readingPrefs.uiScale <= UI_SCALES[0]}
                  onclick={() => readingPrefs.stepUiScale(-1)}
                >−</button>
                <span class="min-w-[44px] text-center font-medium text-ink tabular-nums" data-testid="reading-scale-value">{readingPrefs.uiScale}%</span>
                <button
                  type="button"
                  class="btn h-7 w-7 p-0 text-sm"
                  aria-label="放大界面"
                  disabled={readingPrefs.uiScale >= UI_SCALES[UI_SCALES.length - 1]}
                  onclick={() => readingPrefs.stepUiScale(1)}
                >+</button>
                {#if readingPrefs.uiScale !== 100}
                  <button
                    type="button"
                    class="btn btn-quiet h-7 px-2 text-xs text-accent-text"
                    onclick={() => readingPrefs.resetUiScale()}
                  >重置</button>
                {/if}
              </div>
            </div>
            <div class="flex items-center justify-between gap-2">
              <span class="shrink-0 text-ink-2">看帖字号</span>
              <Segmented
                size="sm"
                label="看帖字号"
                value={readingPrefs.fontSize}
                options={[
                  { value: 'sm', label: '小' },
                  { value: 'md', label: '标准' },
                  { value: 'lg', label: '大' },
                  { value: 'xl', label: '特大' },
                ]}
                onchange={(v) => readingPrefs.setFontSize(v)}
              />
            </div>
            <div class="flex items-center justify-between gap-2 max-md:hidden">
              <span class="shrink-0 text-ink-2">看帖版宽</span>
              <Segmented
                size="sm"
                label="看帖版宽"
                value={readingPrefs.threadWidth}
                options={[
                  { value: 'narrow', label: '聚焦' },
                  { value: 'standard', label: '舒展' },
                  { value: 'wide', label: '宽屏' },
                  { value: 'full', label: '通栏' },
                ]}
                onchange={(v) => readingPrefs.setThreadWidth(v)}
              />
            </div>
            <div class="flex items-center justify-between gap-2 max-md:hidden">
              <span class="shrink-0 text-ink-2">楼层布局</span>
              <Segmented
                size="sm"
                label="楼层布局"
                value={readingPrefs.postLayout}
                options={[
                  { value: 'stream', label: '现代单栏' },
                  { value: 'classic', label: '经典双栏' },
                ]}
                onchange={(v) => readingPrefs.setPostLayout(v)}
              />
            </div>
            <div class="flex items-center justify-between gap-2">
              <span class="shrink-0 text-ink-2">图片大小</span>
              <Segmented
                size="sm"
                label="图片大小"
                value={readingPrefs.imageSize}
                options={[
                  { value: 'compact', label: '紧凑' },
                  { value: 'medium', label: '适中' },
                  { value: 'full', label: '原图' },
                ]}
                onchange={(v) => readingPrefs.setImageSize(v)}
              />
            </div>
            <div class="flex items-center justify-between gap-2">
              <span class="shrink-0 text-ink-2">归属地</span>
              <Segmented
                size="sm"
                label="归属地显示"
                value={readingPrefs.hideIpLocation ? 'hide' : 'show'}
                options={[
                  { value: 'show', label: '显示' },
                  { value: 'hide', label: '隐藏' },
                ]}
                onchange={(v) => readingPrefs.setHideIpLocation(v === 'hide')}
              />
            </div>
          </div>
        </div>
      {/if}
    </div>
  </header>
{/if}

{#if searchOpen && hasDetail}
  <div class="flex shrink-0 items-center gap-2 border-b border-line bg-bg px-5 py-2 max-md:px-4">
    <Search size={14} class="shrink-0 text-ink-3" />
    <input
      bind:this={searchInput}
      type="search"
      class="min-w-0 flex-1 bg-transparent text-sm outline-none placeholder:text-ink-3 max-md:min-h-9 max-md:text-base pointer-coarse:min-h-9 pointer-coarse:text-base"
      placeholder="搜本页正文、作者，或输入 #12 跳楼"
      aria-label="帖内搜索"
      value={searchQuery}
      oninput={(e) => {
        onSearchQueryChange((e.currentTarget as HTMLInputElement).value);
        onSearchInput();
      }}
      onkeydown={(e) => {
        if (e.key === 'Enter' && !isImeComposing(e)) {
          const floorNum = parseFloorQuery(searchQuery);
          if (floorNum !== null) onJumpFloor(floorNum);
        }
      }}
    />
    {#if searchQuery.trim()}
      <span class="shrink-0 text-xs tabular-nums text-ink-3">{matchCount} 条</span>
    {/if}
    <button
      type="button"
      class="flex size-6 items-center justify-center rounded-sm text-ink-3 hover:bg-hover hover:text-ink pointer-coarse:size-9"
      aria-label="关闭搜帖"
      onclick={onCloseSearch}
    >
      <X size={13} />
    </button>
  </div>
{/if}
