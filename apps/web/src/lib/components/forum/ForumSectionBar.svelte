<script lang="ts">
  import Segmented from '$lib/components/ui/Segmented.svelte';
  import type { ForumGoodClassify, ForumNavTab } from '$lib/types';
  import { scrollFade } from '$lib/utils/scroll-fade';

  interface SectionOption {
    value: string;
    label: string;
  }

  interface Props {
    showModTabs: boolean;
    section: string;
    sections: SectionOption[];
    goodOnly: boolean;
    isHotTab: boolean;
    isLatestTab: boolean;
    customNavTabs: ForumNavTab[];
    sort: number;
    goodClassifies: ForumGoodClassify[];
    goodClassId: number;
    onSelectSection: (value: string) => void;
    onSelectGoodTab: () => void;
    onSelectHotTab: () => void;
    onSelectLatestTab: () => void;
    onSelectSort: (nextSort: number) => void;
    onSelectGoodClass: (classId: number) => void;
    onCustomNavTab: (tab: ForumNavTab) => void;
  }

  let {
    showModTabs,
    section,
    sections,
    goodOnly,
    isHotTab,
    isLatestTab,
    customNavTabs,
    sort,
    goodClassifies,
    goodClassId,
    onSelectSection,
    onSelectGoodTab,
    onSelectHotTab,
    onSelectLatestTab,
    onSelectSort,
    onSelectGoodClass,
    onCustomNavTab,
  }: Props = $props();
</script>

<!-- 吸顶分区栏与吧内分类条（仅贴吧内容与分类吸顶，吧头随滚动折叠） -->
{#if showModTabs || section === 'feed'}
  <div
    class="sticky top-0 z-20 -mx-5 border-b border-line bg-panel/95 px-5 backdrop-blur-md max-md:-mx-3.5 max-md:px-3.5"
    data-testid="forum-sticky-tabs"
  >
    {#if showModTabs}
      <div class="relative flex min-w-0 items-center py-1.5 {section === 'feed' ? 'border-b border-line/60' : ''}">
        <div class="min-w-0 flex-1 overflow-x-auto pr-5" {@attach scrollFade}>
          <Segmented
            value={section}
            label="本吧分区"
            options={sections}
            onchange={onSelectSection}
          />
        </div>
        <div
          class="pointer-events-none absolute top-1.5 right-0 bottom-1.5 w-6 bg-gradient-to-l from-panel/95 to-transparent"
          aria-hidden="true"
        ></div>
      </div>
    {/if}

    {#if section === 'feed'}
      <div data-testid="forum-feed-controls">
        <!-- 贴吧原生分类下划线 Tab（精华 · 热门 · 最新 · 扩展分类） -->
        <nav
          class="flex h-9 min-w-0 items-center gap-5 overflow-x-auto max-md:gap-4"
          aria-label="吧内分类"
          data-testid="forum-native-tabs"
          {@attach scrollFade}
        >
          <button
            type="button"
            class="relative flex h-9 shrink-0 items-center whitespace-nowrap px-0.5 transition-colors max-md:min-h-9 pointer-coarse:min-h-9 {goodOnly
              ? 'text-[13.5px] font-semibold text-ink'
              : 'text-[13px] font-medium text-ink-2 hover:text-ink'}"
            aria-current={goodOnly ? 'page' : undefined}
            data-testid="forum-tab-good"
            onclick={onSelectGoodTab}
          >
            精华
            {#if goodOnly}
              <span class="absolute bottom-0 left-1/2 h-[2.5px] w-4.5 -translate-x-1/2 rounded-full bg-accent"></span>
            {/if}
          </button>
          <button
            type="button"
            class="relative flex h-9 shrink-0 items-center whitespace-nowrap px-0.5 transition-colors max-md:min-h-9 pointer-coarse:min-h-9 {isHotTab
              ? 'text-[13.5px] font-semibold text-ink'
              : 'text-[13px] font-medium text-ink-2 hover:text-ink'}"
            aria-current={isHotTab ? 'page' : undefined}
            data-testid="forum-tab-hot"
            onclick={onSelectHotTab}
          >
            热门
            {#if isHotTab}
              <span class="absolute bottom-0 left-1/2 h-[2.5px] w-4.5 -translate-x-1/2 rounded-full bg-accent"></span>
            {/if}
          </button>
          <button
            type="button"
            class="relative flex h-9 shrink-0 items-center whitespace-nowrap px-0.5 transition-colors max-md:min-h-9 pointer-coarse:min-h-9 {isLatestTab
              ? 'text-[13.5px] font-semibold text-ink'
              : 'text-[13px] font-medium text-ink-2 hover:text-ink'}"
            aria-current={isLatestTab ? 'page' : undefined}
            data-testid="forum-tab-latest"
            onclick={onSelectLatestTab}
          >
            最新
            {#if isLatestTab}
              <span class="absolute bottom-0 left-1/2 h-[2.5px] w-4.5 -translate-x-1/2 rounded-full bg-accent"></span>
            {/if}
          </button>
          {#each customNavTabs as nt (nt.tab_id)}
            <button
              type="button"
              class="relative flex h-9 shrink-0 items-center whitespace-nowrap px-0.5 text-[13px] font-medium text-ink-2 transition-colors hover:text-ink max-md:min-h-9 pointer-coarse:min-h-9"
              onclick={() => onCustomNavTab(nt)}
            >
              {nt.tab_name}
            </button>
          {/each}
        </nav>

        <!-- 二级细排序条（仅在「最新」下显示，对齐百度贴吧「回复 / 发布」） -->
        {#if isLatestTab}
          <div
            class="flex items-center justify-end gap-2 border-t border-line/50 py-1.5"
            data-testid="forum-sort-bar"
          >
            <span class="text-[11px] text-ink-3">看贴排序</span>
            <div class="inline-flex items-center rounded-full border border-line/60 bg-sunken p-0.5">
              <button
                type="button"
                class="h-5.5 rounded-full px-2.5 text-[11px] font-medium transition-colors max-md:min-h-9 pointer-coarse:min-h-9 {sort === 0
                  ? 'bg-panel text-ink shadow-2xs'
                  : 'text-ink-3 hover:text-ink-2'}"
                aria-pressed={sort === 0}
                data-testid="forum-sort-reply"
                onclick={() => onSelectSort(0)}
              >
                回复
              </button>
              <button
                type="button"
                class="h-5.5 rounded-full px-2.5 text-[11px] font-medium transition-colors max-md:min-h-9 pointer-coarse:min-h-9 {sort === 1
                  ? 'bg-panel text-ink shadow-2xs'
                  : 'text-ink-3 hover:text-ink-2'}"
                aria-pressed={sort === 1}
                data-testid="forum-sort-publish"
                onclick={() => onSelectSort(1)}
              >
                发布
              </button>
            </div>
          </div>
        {/if}

        <!-- 精华二级分类胶囊（仅在「精华」下且接口返回分类时显示） -->
        {#if goodOnly && goodClassifies.length > 0}
          <div
            class="flex min-w-0 items-center gap-1.5 overflow-x-auto border-t border-line/50 py-2"
            data-testid="forum-good-classifies"
            {@attach scrollFade}
          >
            <button
              type="button"
              class="h-6 shrink-0 rounded-full px-2.5 text-[11.5px] font-medium whitespace-nowrap transition-colors max-md:min-h-9 pointer-coarse:min-h-9 {goodClassId === 0
                ? 'bg-accent-soft text-accent-text'
                : 'bg-sunken/80 text-ink-2 hover:bg-hover hover:text-ink'}"
              aria-pressed={goodClassId === 0}
              onclick={() => onSelectGoodClass(0)}
            >
              全部
            </button>
            {#each goodClassifies as cls (cls.class_id)}
              <button
                type="button"
                class="h-6 shrink-0 rounded-full px-2.5 text-[11.5px] font-medium whitespace-nowrap transition-colors max-md:min-h-9 pointer-coarse:min-h-9 {goodClassId === cls.class_id
                  ? 'bg-accent-soft text-accent-text'
                  : 'bg-sunken/80 text-ink-2 hover:bg-hover hover:text-ink'}"
                aria-pressed={goodClassId === cls.class_id}
                onclick={() => onSelectGoodClass(cls.class_id)}
              >
                {cls.class_name}
              </button>
            {/each}
          </div>
        {/if}
      </div>
    {/if}
  </div>
{/if}
