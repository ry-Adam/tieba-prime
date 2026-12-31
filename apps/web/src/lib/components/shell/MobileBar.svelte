<script lang="ts">
  import ArrowLeft from 'lucide-svelte/icons/arrow-left';
  import Bell from 'lucide-svelte/icons/bell';
  import ChevronRight from 'lucide-svelte/icons/chevron-right';
  import Compass from 'lucide-svelte/icons/compass';
  import Home from 'lucide-svelte/icons/home';
  import Search from 'lucide-svelte/icons/search';
  import Sparkles from 'lucide-svelte/icons/sparkles';
  import UserRound from 'lucide-svelte/icons/user-round';
  import Avatar from '$lib/components/ui/Avatar.svelte';
  import { data } from '$lib/stores/data.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import { workspace, type MobileRootKey } from '$lib/stores/workspace.svelte';
  import { forumTitle } from '$lib/utils/format';
  import { navActiveRoot } from './nav';

  let { part }: { part: 'top' | 'bottom' } = $props();
  const isRootTab = $derived(workspace.isMobileRoot(workspace.activeId));
  const canBack = $derived(!isRootTab);
  const isSearchPage = $derived(workspace.active.kind === 'page' && workspace.active.page === 'search');
  const hasUnread = $derived(data.unreadMessages > 0);

  function openMobileSearch() {
    const active = workspace.active;
    if (active.kind === 'forum') {
      const fname = (active.fname || active.title).replace(/吧$/, '').trim();
      data.setSearchForumScope({ fid: active.fid, fname });
    } else if (active.kind === 'thread' && activeThreadForum) {
      data.setSearchForumScope({ fid: activeThreadForum.fid, fname: activeThreadForum.fname });
    } else {
      data.setSearchForumScope(null);
    }
    workspace.openPage('search');
  }
  const activeForumMeta = $derived.by(() => {
    const active = workspace.active;
    if (active.kind !== 'forum') return null;
    const forum = data.forum(active.fid);
    const fname = active.fname || forum?.fname || active.title || '';
    const signed = data.signForums?.forums.find((f) => Number(f.fid) === active.fid || f.fname === fname);
    const recent = data.recentForums.find((f) => f.fid === active.fid || f.fname === fname);
    const seed = data.getForumSeed(active.fid);
    const avatar = active.avatar || forum?.avatar_url || seed?.avatar_url || signed?.avatar || recent?.avatar || '';
    const level = signed?.user_level || 0;
    const collapsed =
      workspace.forumScrollMeta?.tabId === active.id && workspace.forumScrollMeta.collapsed;
    return { fid: active.fid, fname, avatar, level, collapsed };
  });
  const activeThreadForum = $derived.by(() => {
    const active = workspace.active;
    if (active.kind !== 'thread') return null;
    const seed = data.getThreadSeed(active.tid);
    const fid = active.fid || seed?.fid || 0;
    const forum = fid ? data.forum(fid) : undefined;
    const fname = active.fname || forum?.fname || seed?.fname || '';
    if (!fid || !fname) return null;
    const signed = data.signForums?.forums.find((f) => Number(f.fid) === fid || f.fname === fname);
    const recent = data.recentForums.find((f) => f.fid === fid || f.fname === fname);
    const avatar = forum?.avatar_url || signed?.avatar || recent?.avatar || '';
    return { fid, fname, avatar };
  });
  const bottomItems: Array<{ key: MobileRootKey; short: string; label: string; icon: typeof Home }> = [
    { key: 'home', short: '首页', label: '首页', icon: Home },
    { key: 'forums', short: '进吧', label: '进吧', icon: Compass },
    { key: 'messages', short: '消息', label: '消息', icon: Bell },
    { key: 'mine', short: '我的', label: '我的', icon: UserRound },
  ];
</script>

{#if part === 'top'}
  <header
    class="flex h-[calc(2.75rem+env(safe-area-inset-top,0px))] shrink-0 items-center gap-1 pt-[env(safe-area-inset-top,0px)] pr-[max(0.5rem,env(safe-area-inset-right,0px))] pl-[max(0.5rem,env(safe-area-inset-left,0px))] transition-colors duration-200 {activeForumMeta &&
    !activeForumMeta.collapsed
      ? 'border-b border-transparent bg-accent-soft/35'
      : 'border-b border-line/80 bg-panel/92 backdrop-blur-md'}"
    data-testid="mobile-topbar"
    data-forum-collapsed={activeForumMeta ? String(activeForumMeta.collapsed) : undefined}
  >
    {#if canBack}
      <button
        class="btn btn-quiet btn-icon size-9"
        data-testid="mobile-back-btn"
        onclick={() => workspace.back()}
        aria-label="返回上一页"
      ><ArrowLeft size={18} /></button>
    {:else if workspace.active.kind === 'home'}
      <img src="./favicon.svg" alt="" class="ml-2 mr-1 size-5 shrink-0" width="20" height="20" />
    {/if}
    {#if activeThreadForum}
      <div class="flex min-w-0 flex-1 items-center">
        <button
          type="button"
          class="inline-flex max-w-full items-center gap-1.5 rounded-full border border-line bg-sunken/70 py-0.5 pr-2 pl-1 text-[11.5px] font-medium text-ink transition-colors hover:bg-hover"
          onclick={() => workspace.openForum(activeThreadForum.fid, activeThreadForum.fname)}
        >
          <Avatar src={activeThreadForum.avatar} name={forumTitle(activeThreadForum.fname)} size={18} seed={activeThreadForum.fname} />
          <span class="truncate">{forumTitle(activeThreadForum.fname)}</span>
          <ChevronRight size={12} class="shrink-0 text-ink-3" />
        </button>
      </div>
    {:else if activeForumMeta}
      <div class="flex min-w-0 flex-1 items-center pl-0.5">
        <button
          type="button"
          class="flex min-w-0 max-w-full items-center gap-2 rounded-full py-0.5 pr-2 text-left transition-all duration-200 {activeForumMeta.collapsed
            ? 'translate-y-0 opacity-100 hover:bg-hover/70'
            : 'pointer-events-none translate-y-1 opacity-0'}"
          tabindex={activeForumMeta.collapsed ? 0 : -1}
          aria-hidden={!activeForumMeta.collapsed}
          data-testid="mobile-topbar-forum-title"
          onclick={() => workspace.requestForumScrollTop()}
        >
          <Avatar
            src={activeForumMeta.avatar}
            name={forumTitle(activeForumMeta.fname)}
            size={22}
            seed={String(activeForumMeta.fid)}
            square
          />
          <span class="truncate text-[14.5px] font-semibold tracking-tight text-ink">
            {forumTitle(activeForumMeta.fname)}
          </span>
          {#if activeForumMeta.level > 0}
            <span class="inline-flex h-4 shrink-0 items-center rounded-full bg-accent-soft px-1.5 text-[10px] leading-none font-semibold text-accent-text tabular-nums">
              Lv.{activeForumMeta.level}
            </span>
          {/if}
        </button>
      </div>
    {:else}
      <h1 class="min-w-0 flex-1 truncate text-[15px] font-semibold tracking-tight {canBack ? '' : workspace.active.kind === 'home' ? 'pl-1' : 'pl-2'}">{workspace.active.title}</h1>
    {/if}
    {#if !isSearchPage}
      <button
        class="btn btn-quiet btn-icon size-9"
        data-testid="mobile-search-btn"
        onclick={openMobileSearch}
        aria-label={workspace.active.kind === 'forum' ? '搜本吧' : '搜索'}
        title={workspace.active.kind === 'forum' ? '搜本吧帖子' : '搜索'}
      ><Search size={18} /></button>
    {/if}
    <button
      class="btn btn-quiet btn-icon size-9 {ui.assistantOpen ? 'text-accent-text' : ''}"
      onclick={() => {
        ui.assistantOpen = true;
      }}
      aria-label="打开助手"
    >
      <Sparkles size={18} />
    </button>
  </header>
{:else}
  <nav
    class="flex shrink-0 border-t border-line/80 bg-panel/92 pr-[env(safe-area-inset-right,0px)] pb-[env(safe-area-inset-bottom,0px)] pl-[env(safe-area-inset-left,0px)] backdrop-blur-md"
    aria-label="主导航"
    data-testid="mobile-bottom-nav"
  >
    {#each bottomItems as item (item.key)}
      {const active = $derived(navActiveRoot(item.key))}
      <button
        class="relative flex h-12 min-w-0 flex-1 flex-col items-center justify-center gap-0.5 text-[10px] whitespace-nowrap {active
          ? 'font-medium text-accent-text'
          : 'text-ink-3'}"
        data-testid="nav-item-{item.key}"
        aria-label={item.label}
        aria-current={active ? 'page' : undefined}
        onclick={() => workspace.switchRootTab(item.key)}
      >
        <span class="flex h-6 w-10 items-center justify-center rounded-full transition-colors {active ? 'bg-accent-soft' : ''}">
          <item.icon size={19} strokeWidth={active ? 2.2 : 1.75} />
        </span>
        <span class="leading-none">{item.short}</span>
        {#if item.key === 'messages' && hasUnread}
          <span
            class="absolute top-1.5 left-1/2 ml-2 size-1.5 rounded-full bg-accent ring-2 ring-panel"
            data-testid="nav-badge-messages"
            aria-label="有未读消息"
          ></span>
        {/if}
      </button>
    {/each}
  </nav>
{/if}
