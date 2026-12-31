<script lang="ts">
  import LogIn from 'lucide-svelte/icons/log-in';
  import { uniqueKey } from '$lib/utils/dedupe';
  import Pin from 'lucide-svelte/icons/pin';
  import PinOff from 'lucide-svelte/icons/pin-off';
  import Plus from 'lucide-svelte/icons/plus';
  import ShieldCheck from 'lucide-svelte/icons/shield-check';
  import X from 'lucide-svelte/icons/x';
  import { data } from '$lib/stores/data.svelte';
  import { swrCache } from '$lib/stores/swr-cache';
  import { ui } from '$lib/stores/ui.svelte';
  import { workspace } from '$lib/stores/workspace.svelte';
  import type { Forum } from '$lib/types';
  import { forumTitle } from '$lib/utils/format';
  import { prefetchOnIntent } from '$lib/utils/prefetch';
  import Avatar from '../ui/Avatar.svelte';

  const managedList = $derived(
    data.forums.value.filter((f) => f.bawu_role !== 'none' && f.mod_check_status === 'confirmed'),
  );
  const followedList = $derived(
    data.forums.value.filter((f) => f.bawu_role === 'none' || f.mod_check_status !== 'confirmed'),
  );
  const pinnedActive = $derived(ui.sidebarPinnedActive);
  const drawerOpen = $derived(ui.sidebarDrawerOpen && !pinnedActive);
  const isOpen = $derived(pinnedActive || drawerOpen);
  const mode = $derived<'docked' | 'drawer' | 'hidden'>(
    pinnedActive ? 'docked' : drawerOpen ? 'drawer' : 'hidden',
  );
  const canPin = $derived(!ui.mobile && ui.width >= 1360);

  // 悬浮抽屉打开时登记到确定性层栈：桌面壳内嵌网页自动抓快照并隐藏，避免 z-index 穿模
  $effect(() => {
    if (!drawerOpen) return;
    return ui.pushLayer('sidebar-drawer', () => {
      const hadFocus = document.activeElement?.closest('[data-testid="sidebar-drawer"]') != null;
      ui.closeSidebarDrawer();
      if (hadFocus) {
        requestAnimationFrame(() => {
          document.querySelector<HTMLElement>('[data-testid="sidebar-toggle"]')?.focus();
        });
      }
    });
  });

  function closeAndFocusToggle() {
    if (drawerOpen) {
      ui.closeSidebarDrawer();
      requestAnimationFrame(() => {
        document.querySelector<HTMLElement>('[data-testid="sidebar-toggle"]')?.focus();
      });
    } else if (pinnedActive) {
      ui.unpinSidebar();
      requestAnimationFrame(() => {
        document.querySelector<HTMLElement>('[data-testid="sidebar-toggle"]')?.focus();
      });
    }
  }

  function openForum(forum: Forum) {
    workspace.openForum(forum.fid, forum.fname);
    if (drawerOpen) {
      ui.closeSidebarDrawer();
    }
  }

  function openForumSearch() {
    data.prepareForumSearch();
    workspace.openPage('search');
    if (drawerOpen) {
      ui.closeSidebarDrawer();
    }
  }
</script>

{#snippet forumGroup(title: string, forums: Forum[], showAdd: boolean)}
  {#if forums.length || showAdd}
    <div class="mt-4 first:mt-1">
      <div class="flex items-center px-2.5 pb-1.5 text-xs font-medium text-ink-3">
        <span class="flex-1">{title}</span>
        {#if showAdd}
          <button
            type="button"
            class="flex size-5 items-center justify-center rounded-md text-ink-3 hover:bg-hover hover:text-ink"
            onclick={openForumSearch}
            aria-label="添加贴吧"
            title="添加贴吧"
          >
            <Plus size={13} />
          </button>
        {/if}
      </div>
      <ul class="flex flex-col gap-0.5">
        {#each forums as forum, __i (uniqueKey(forum.fid, __i))}
          {const active = $derived(workspace.active.kind === 'forum' && workspace.active.fid === forum.fid)}
          <li>
            <button
              type="button"
              class="flex h-9 w-full items-center gap-2.5 rounded-lg px-2.5 text-sm transition-colors {active
                ? 'bg-accent-soft font-medium text-accent-text'
                : 'text-ink-2 hover:bg-hover hover:text-ink'}"
              aria-current={active ? 'page' : undefined}
              title={forum.mod_check_status === 'unknown'
                ? `${forumTitle(forum.fname)}（身份待核对）`
                : forum.bawu_role !== 'none'
                  ? `${forumTitle(forum.fname)} · ${data.patrolForumLabel(forum)}`
                  : forumTitle(forum.fname)}
              {@attach prefetchOnIntent(() => swrCache.prefetchForum(forum.fid))}
              onclick={() => openForum(forum)}
            >
              <Avatar src={forum.avatar_url} name={forum.fname} seed={String(forum.fid)} size={22} square />
              <span class="flex-1 truncate text-left">{forumTitle(forum.fname)}</span>
              {#if forum.mod_check_status === 'unknown'}
                <span class="size-1.5 shrink-0 rounded-full bg-ink-3/50" aria-label="身份待核对"></span>
              {:else if forum.patrol_enabled}
                <ShieldCheck
                  size={14}
                  class="shrink-0 {data.patrolStatus?.running ? 'text-ok-text' : 'text-warn-text'}"
                  aria-label={data.patrolForumLabel(forum)}
                />
              {/if}
            </button>
          </li>
        {/each}
      </ul>
    </div>
  {/if}
{/snippet}

{#if drawerOpen}
  <button
    type="button"
    class="fixed inset-x-0 top-14 bottom-0 z-40 animate-[fade_.15s_ease-out] bg-scrim backdrop-blur-[1px]"
    data-testid="sidebar-backdrop"
    aria-label="关闭导航栏"
    onclick={closeAndFocusToggle}
  ></button>
{/if}

<aside
  id="app-sidebar"
  data-testid="sidebar"
  aria-label="导航"
  data-sidebar-mode={mode}
  data-sidebar-state={isOpen ? 'open' : 'closed'}
  class={pinnedActive
    ? 'flex h-full w-[264px] shrink-0 flex-col border-r border-line bg-bg select-none'
    : drawerOpen
      ? 'fixed top-14 bottom-0 left-0 z-50 flex w-[264px] animate-[slide-in-left_.18s_ease-out] flex-col border-r border-line bg-panel shadow-pop select-none'
      : 'hidden'}
>
  <div class="flex h-14 shrink-0 items-center gap-2 border-b border-line px-3">
    <img src="./favicon.svg" alt="" class="size-6 shrink-0" width="24" height="24" />
    <span class="flex-1 truncate text-[14px] font-semibold tracking-tight text-ink">我的贴吧</span>
    {#if canPin}
      <button
        type="button"
        class="btn btn-quiet btn-icon size-8 text-ink-3 hover:text-ink"
        aria-label={pinnedActive ? '取消固定侧栏' : '固定侧栏'}
        title={pinnedActive ? '取消固定侧栏' : '固定侧栏'}
        onclick={() => (pinnedActive ? ui.unpinSidebar() : ui.pinSidebar())}
      >
        {#if pinnedActive}<PinOff size={15} />{:else}<Pin size={15} />{/if}
      </button>
    {/if}
    <button
      type="button"
      class="btn btn-quiet btn-icon size-8 text-ink-3 hover:text-ink"
      aria-label="关闭导航栏"
      title="关闭导航栏"
      onclick={closeAndFocusToggle}
    >
      <X size={16} />
    </button>
  </div>

  <div class="scroll-y min-h-0 flex-1 px-2.5 py-2.5">
    {#if !data.forums.value.length && data.forums.loaded}
      <div class="mt-2 rounded-xl border border-dashed border-line-strong bg-panel/60 p-4 text-center">
        <p class="text-xs leading-relaxed text-ink-3">
          {data.accounts.value.length === 0 ? '登录后显示关注的贴吧' : '暂无贴吧'}
        </p>
        <div class="mt-3 flex flex-col gap-2">
          {#if data.accounts.value.length === 0}
            <button
              type="button"
              class="btn btn-primary h-8 w-full text-xs"
              data-testid="sidebar-login-btn"
              onclick={() => {
                ui.openLogin();
                if (drawerOpen) ui.closeSidebarDrawer();
              }}
            >
              <LogIn size={13} />登录账号
            </button>
          {/if}
          <button
            type="button"
            class="btn h-8 w-full text-xs"
            data-testid="sidebar-add-forum-btn"
            onclick={openForumSearch}
          >
            <Plus size={13} />添加贴吧
          </button>
        </div>
      </div>
    {:else}
      {@render forumGroup('我管理的吧', managedList, false)}
      {@render forumGroup('我关注的吧', followedList, true)}
    {/if}
  </div>

  <div class="shrink-0 border-t border-line p-2.5">
    <button
      type="button"
      class="btn h-9 w-full justify-center text-xs"
      onclick={openForumSearch}
    >
      <Plus size={14} />添加贴吧
    </button>
  </div>
</aside>
