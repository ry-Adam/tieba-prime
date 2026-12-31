<script lang="ts">
  import { untrack } from 'svelte';
  import Bell from 'lucide-svelte/icons/bell';
  import ChevronLeft from 'lucide-svelte/icons/chevron-left';
  import ChevronRight from 'lucide-svelte/icons/chevron-right';
  import ClipboardList from 'lucide-svelte/icons/clipboard-list';
  import Filter from 'lucide-svelte/icons/filter';
  import Info from 'lucide-svelte/icons/info';
  import Repeat from 'lucide-svelte/icons/repeat';
  import ScanSearch from 'lucide-svelte/icons/scan-search';
  import ShieldCheck from 'lucide-svelte/icons/shield-check';
  import SlidersHorizontal from 'lucide-svelte/icons/sliders-horizontal';
  import Sparkles from 'lucide-svelte/icons/sparkles';
  import UserRound from 'lucide-svelte/icons/user-round';
  import AccountsSection from '$lib/components/settings/AccountsSection.svelte';
  import AiAndModelsSection from '$lib/components/settings/AiAndModelsSection.svelte';
  import AuditSection from '$lib/components/settings/AuditSection.svelte';
  import ConnectionSection from '$lib/components/settings/ConnectionSection.svelte';
  import NotifySection from '$lib/components/settings/NotifySection.svelte';
  import UpdateSection from '$lib/components/settings/UpdateSection.svelte';
  import LazyView from '$lib/components/shell/LazyView.svelte';
  import { data } from '$lib/stores/data.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import { updateStore } from '$lib/stores/update.svelte';
  import { workspace } from '$lib/stores/workspace.svelte';
  import { displayName } from '$lib/utils/format';
  import type { IconType } from '$lib/utils/icon';

  const loadDisclaimerModal = () => import('$lib/components/overlays/FirstRunDisclaimerModal.svelte');

  type SectionKey = 'accounts' | 'ai' | 'connection' | 'notify' | 'audit' | 'about';

  interface NavItemBase {
    id: string;
    label: string;
    /** 当前状态，例如账号名、主题；没有就不显示 */
    state?: string;
    icon: IconType;
    tone: string;
    testId?: string;
  }

  interface SectionItem extends NavItemBase {
    kind: 'section';
    key: SectionKey;
  }

  interface ActionItem extends NavItemBase {
    kind: 'action';
    run: () => void;
  }

  type NavItem = SectionItem | ActionItem;

  interface NavGroup {
    id: string;
    title: string;
    items: NavItem[];
  }

  function normalizeSection(raw: string): { key: SectionKey; aiFocus: 'models' | 'assistant' | null; explicit: boolean } {
    if (raw === 'models') return { key: 'ai', aiFocus: 'models', explicit: true };
    if (raw === 'assistant') return { key: 'ai', aiFocus: 'assistant', explicit: true };
    if (raw === 'ai') return { key: 'ai', aiFocus: null, explicit: true };
    if (raw === 'connection' || raw === 'notify' || raw === 'audit' || raw === 'about') {
      return { key: raw, aiFocus: null, explicit: true };
    }
    return { key: 'accounts', aiFocus: null, explicit: false };
  }

  const initial = normalizeSection(workspace.settingsSection);
  let activeKey = $state<SectionKey>(initial.key);
  let aiSubFocus = $state<'models' | 'assistant' | null>(initial.aiFocus);
  // 移动端默认展示清爽的分组设置主页；仅当外部显式指定非默认子页（如模型/助手/提醒/外观/记录）时直达子页
  let mobileDetail = $state(initial.explicit);
  let disclaimerOpen = $state(false);
  let lastHandledRaw = workspace.settingsSection;
  let scroller = $state<HTMLElement>();

  const SECTION_META: Record<SectionKey, { label: string }> = {
    accounts: { label: '账号管理' },
    ai: { label: 'AI 助手与模型' },
    connection: { label: '外观与连接' },
    notify: { label: '消息提醒' },
    audit: { label: '操作记录' },
    about: { label: '关于与更新' },
  };

  const groups = $derived.by<NavGroup[]>(() => {
    const browseAndModItems: NavItem[] = [
      {
        id: 'rules-browse',
        kind: 'action',
        label: '逛吧过滤规则',
        icon: Filter,
        tone: 'bg-sunken text-ink-2',
        run: () => {
          ui.rulesScope = 'browse_control';
          workspace.openPage('rules');
        },
      },
    ];
    if (data.showModTools) {
      browseAndModItems.push(
        {
          id: 'rules-patrol',
          kind: 'action',
          label: '吧务规则与巡检',
          icon: ScanSearch,
          tone: 'bg-accent-soft text-accent-text',
          run: () => {
            ui.rulesScope = 'forum_patrol';
            workspace.openPage('rules');
          },
        },
        {
          id: 'batch-loop',
          kind: 'action',
          label: '批量处置与循封',
          icon: Repeat,
          tone: 'bg-warn-soft text-warn-text',
          run: () => {
            workspace.openPage('batch');
          },
        },
      );
    }

    return [
      {
        id: 'general',
        title: '常用设置',
        items: [
          {
            id: 'accounts',
            kind: 'section',
            key: 'accounts',
            label: '账号管理',
            state: data.defaultAccount ? displayName(data.defaultAccount) : '未登录',
            icon: UserRound,
            tone: 'bg-accent-soft text-accent-text',
          },
          {
            id: 'ai',
            kind: 'section',
            key: 'ai',
            label: 'AI 助手与模型',
            icon: Sparkles,
            tone: 'bg-accent-soft text-accent-text',
          },
          {
            id: 'connection',
            kind: 'section',
            key: 'connection',
            label: '外观与连接',
            state: ui.resolvedTheme === 'dark' ? '深色' : '浅色',
            icon: SlidersHorizontal,
            tone: 'bg-sunken text-ink-2',
          },
          {
            id: 'notify',
            kind: 'section',
            key: 'notify',
            label: '消息提醒',
            icon: Bell,
            tone: 'bg-sunken text-ink-2',
          },
        ],
      },
      {
        id: 'browse-mod',
        title: '逛吧与吧务',
        items: browseAndModItems,
      },
      {
        id: 'records-about',
        title: '记录与关于',
        items: [
          {
            id: 'audit',
            kind: 'section',
            key: 'audit',
            label: '操作记录',
            icon: ClipboardList,
            tone: 'bg-sunken text-ink-2',
          },
          {
            id: 'about',
            kind: 'section',
            key: 'about',
            label: SECTION_META.about.label,
            state: updateStore.currentVersion,
            icon: Info,
            tone: 'bg-sunken text-ink-2',
          },
          {
            id: 'disclaimer',
            kind: 'action',
            label: '使用须知与免责声明',
            icon: ShieldCheck,
            tone: 'bg-sunken text-ink-2',
            testId: 'settings-disclaimer-btn',
            run: () => {
              disclaimerOpen = true;
            },
          },
        ],
      },
    ];
  });

  function selectSection(key: SectionKey) {
    activeKey = key;
    aiSubFocus = null;
    lastHandledRaw = key;
    workspace.settingsSection = key;
    if (ui.mobile) mobileDetail = true;
    scroller?.scrollTo(0, 0);
  }

  function backToHome() {
    mobileDetail = false;
    aiSubFocus = null;
    lastHandledRaw = 'accounts';
    workspace.settingsSection = 'accounts';
  }

  $effect(() => {
    if (!ui.mobile || !mobileDetail || ui.drawerOpen || workspace.activeId !== 'page:settings') return;
    return untrack(() => ui.pushLayer('settings-detail', backToHome));
  });

  // 兼容外部调用 workspace.openSettings('models' | 'assistant' | 'accounts' | ...)
  $effect(() => {
    const raw = workspace.settingsSection;
    if (raw === lastHandledRaw) return;
    lastHandledRaw = raw;
    const mapped = normalizeSection(raw);
    activeKey = mapped.key;
    aiSubFocus = mapped.aiFocus;
    if (ui.mobile && mapped.explicit) mobileDetail = true;
    scroller?.scrollTo(0, 0);
  });

  // 兼容历史取值：初次挂载若外部传入 'models' 或 'assistant'，规范回写为 'ai' 方便后续切换
  $effect(() => {
    if (workspace.settingsSection === 'models' || workspace.settingsSection === 'assistant') {
      lastHandledRaw = 'ai';
      workspace.settingsSection = 'ai';
    }
  });
</script>

{#snippet sectionContent()}
  {#if activeKey === 'accounts'}
    <AccountsSection />
  {:else if activeKey === 'ai'}
    <AiAndModelsSection focusSection={aiSubFocus} />
  {:else if activeKey === 'connection'}
    <ConnectionSection />
  {:else if activeKey === 'notify'}
    <NotifySection />
  {:else if activeKey === 'about'}
    <UpdateSection />
  {:else}
    <AuditSection />
  {/if}
{/snippet}

<!-- 统一单实例详情容器：移动端与桌面端导航互斥渲染，避免重复 DOM 节点与横屏双栏冲突，同时保持 sectionContent() 单实例不被旋转卸载 -->
<div class="h-full {ui.mobile && !mobileDetail ? 'bg-bg' : 'bg-panel'}">
  <div class="mx-auto flex h-full max-w-[1040px]">
    {#if ui.mobile}
      {#if !mobileDetail}
        <!-- 移动端设置主页：清爽分组清单，零横滑 Tab、零重复标题 -->
        <div class="scroll-y h-full w-full bg-bg">
          <div class="mx-auto max-w-[640px] px-3.5 pt-[calc(0.875rem+env(safe-area-inset-top,0px))] pb-8">
            <div class="space-y-4">
              {#each groups as group (group.id)}
                <section>
                  <h2 class="mb-2 px-1 text-xs font-medium tracking-wide text-ink-3">{group.title}</h2>
                  <div class="divide-y divide-line overflow-hidden rounded-2xl border border-line bg-panel">
                    {#each group.items as item (item.id)}
                      {const Icon = $derived(item.icon)}
                      <button
                        type="button"
                        class="flex w-full items-center gap-3 px-4 py-3.5 text-left transition-colors hover:bg-hover active:bg-press"
                        data-testid={item.testId}
                        onclick={() => (item.kind === 'section' ? selectSection(item.key) : item.run())}
                      >
                        <span class="flex size-8 shrink-0 items-center justify-center rounded-lg {item.tone}">
                          <Icon size={16} />
                        </span>
                        <span class="min-w-0 flex-1 truncate text-[15px] font-medium text-ink">{item.label}</span>
                        {#if item.state}<span class="max-w-[40%] shrink-0 truncate text-sm text-ink-3">{item.state}</span>{/if}
                        <ChevronRight size={16} class="shrink-0 text-ink-3" />
                      </button>
                    {/each}
                  </div>
                </section>
              {/each}
            </div>
          </div>
        </div>
      {/if}
    {:else}
      <!-- 桌面端：左侧清晰分组导航 -->
      <nav aria-label="设置分类" class="scroll-y w-60 shrink-0 border-r border-line px-3 py-6">
        <div class="space-y-6">
          {#each groups as group (group.id)}
            <div>
              <h3 class="mb-1.5 px-3 text-[11px] font-medium tracking-wide text-ink-3">{group.title}</h3>
              <div class="space-y-0.5">
                {#each group.items as item (item.id)}
                  {const Icon = $derived(item.icon)}
                  {const active = $derived(item.kind === 'section' && item.key === activeKey)}
                  <button
                    type="button"
                    class="flex w-full items-center gap-2.5 rounded-lg px-3 py-2 text-left text-sm transition-colors {active
                      ? 'bg-accent-soft font-medium text-accent-text'
                      : 'text-ink-2 hover:bg-hover hover:text-ink'}"
                    aria-current={active ? 'page' : undefined}
                    data-testid={item.testId}
                    onclick={() => (item.kind === 'section' ? selectSection(item.key) : item.run())}
                  >
                    <Icon size={16} class="shrink-0 {active ? 'text-accent-text' : 'text-ink-3'}" />
                    <span class="min-w-0 flex-1 truncate">{item.label}</span>
                    {#if item.id === 'about'}
                      <span class="shrink-0 text-xs tabular-nums text-ink-3">{item.state}</span>
                    {/if}
                    {#if item.kind === 'action' && item.id !== 'disclaimer'}
                      <ChevronRight size={14} class="shrink-0 text-ink-3" />
                    {/if}
                  </button>
                {/each}
              </div>
            </div>
          {/each}
        </div>
      </nav>
    {/if}

    <!-- 详情内容容器（全局唯一挂载点） -->
    <div
      bind:this={scroller}
      class="scroll-y min-h-0 min-w-0 flex-1 {ui.mobile
        ? 'px-4 pt-[calc(0.75rem+env(safe-area-inset-top,0px))] pb-6'
        : 'px-8 py-7'} {ui.mobile && !mobileDetail ? 'hidden' : 'block'}"
    >
      {#if ui.mobile}
        <div class="mb-3 flex items-center justify-between gap-2 border-b border-line/70 pb-2.5">
          <button
            type="button"
            class="inline-flex min-h-9 shrink-0 items-center gap-0.5 rounded-lg px-1.5 -ml-1.5 text-xs font-medium text-accent-text transition-colors hover:bg-hover active:bg-press"
            data-testid="settings-mobile-back"
            onclick={backToHome}
          >
            <ChevronLeft size={16} />
            <span>全部设置</span>
          </button>
          <h2 class="min-w-0 truncate text-sm font-semibold text-ink">
            {SECTION_META[activeKey].label}
          </h2>
        </div>
      {/if}
      {@render sectionContent()}
    </div>
  </div>
</div>

{#if disclaimerOpen}
  <LazyView
    loader={loadDisclaimerModal}
    props={{ readonly: true, onclose: () => (disclaimerOpen = false) }}
    fallback="none"
  />
{/if}
