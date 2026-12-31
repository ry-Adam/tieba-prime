<script lang="ts">
  import History from 'lucide-svelte/icons/history';
  import Bookmark from 'lucide-svelte/icons/bookmark';
  import Bell from 'lucide-svelte/icons/bell';
  import ChevronDown from 'lucide-svelte/icons/chevron-down';
  import Columns2 from 'lucide-svelte/icons/columns-2';
  import ExternalLink from 'lucide-svelte/icons/external-link';
  import Filter from 'lucide-svelte/icons/filter';
  import Inbox from 'lucide-svelte/icons/inbox';
  import LogIn from 'lucide-svelte/icons/log-in';
  import LogOut from 'lucide-svelte/icons/log-out';
  import MenuIcon from 'lucide-svelte/icons/menu';
  import Moon from 'lucide-svelte/icons/moon';
  import RefreshCw from 'lucide-svelte/icons/refresh-cw';
  import Repeat from 'lucide-svelte/icons/repeat';
  import Scale from 'lucide-svelte/icons/scale';
  import ScanSearch from 'lucide-svelte/icons/scan-search';
  import Search from 'lucide-svelte/icons/search';
  import Settings from 'lucide-svelte/icons/settings';
  import ShieldCheck from 'lucide-svelte/icons/shield-check';
  import X from 'lucide-svelte/icons/x';
  import Sparkles from 'lucide-svelte/icons/sparkles';
  import Sun from 'lucide-svelte/icons/sun';
  import UserCog from 'lucide-svelte/icons/user-cog';
  import { openWebUrl } from '$lib/actions';
  import { api, errorText } from '$lib/api';
  import { connection } from '$lib/stores/connection.svelte';
  import { data } from '$lib/stores/data.svelte';
  import { ui, type MenuItem } from '$lib/stores/ui.svelte';
  import { workspace } from '$lib/stores/workspace.svelte';
  import type { Account } from '$lib/types';
  import { forumTitle } from '$lib/utils/format';
  import { webUrl } from '$lib/utils/links';
  import { displayName } from '$lib/utils/format';
  import { PULL_REFRESH_STATE_EVENT, triggerActivePullRefresh } from '$lib/utils/refresh';
  import Avatar from '../ui/Avatar.svelte';
  import { openMenu } from '../ui/Menu.svelte';
  import { navActive, navTo } from './nav';

  let { lastRead, modKey }: { lastRead: string; modKey: string } = $props();

  const account = $derived(data.defaultAccount);
  const hasUnread = $derived(data.unreadMessages > 0);
  const showModTools = $derived(data.showModTools);
  const sidebarOpen = $derived(ui.sidebarPinnedActive || ui.sidebarDrawerOpen);

  let refreshing = $state(false);
  let refreshFallbackTimer: ReturnType<typeof setTimeout> | null = null;

  $effect(() => {
    const onRefreshState = (e: Event) => {
      const detail = (e as CustomEvent<{ refreshing?: boolean }>).detail;
      refreshing = Boolean(detail?.refreshing);
      if (!refreshing && refreshFallbackTimer) {
        clearTimeout(refreshFallbackTimer);
        refreshFallbackTimer = null;
      }
    };
    window.addEventListener(PULL_REFRESH_STATE_EVENT, onRefreshState);
    return () => {
      window.removeEventListener(PULL_REFRESH_STATE_EVENT, onRefreshState);
      if (refreshFallbackTimer) {
        clearTimeout(refreshFallbackTimer);
        refreshFallbackTimer = null;
      }
    };
  });

  // 切离贴吧/帖子/搜索页时自动清空过期吧内搜索作用域，避免在首页/设置/消息搜索返回 0 结果
  $effect(() => {
    const active = workspace.active;
    if (!active) return;
    if (active.kind === 'forum' || active.kind === 'thread') return;
    if (active.kind === 'page' && active.page === 'search') return;
    if (data.searchForumScope !== null) {
      data.setSearchForumScope(null);
    }
  });

  function handleDesktopRefresh() {
    if (!triggerActivePullRefresh()) return;
    refreshing = true;
    if (refreshFallbackTimer) clearTimeout(refreshFallbackTimer);
    refreshFallbackTimer = setTimeout(() => {
      refreshing = false;
      refreshFallbackTimer = null;
    }, 10_000);
  }

  async function switchAccount(target: Account) {
    if (target.id === account?.id) return;
    try {
      await api.updateAccount(target.id, { is_default: true });
      await data.accounts.load();
      data.resetForAccountSwitch(target.id);
      void data.loadForumsAndReminders(true);
      void data.loadMessageSummary({ accountId: target.id, forceRefresh: true });
      void data.loadSignForums(true);
      ui.toast(`已切换到 ${target.label || displayName(target)}`, 'success');
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    }
  }

  function openModMenu(event: MouseEvent) {
    const items: MenuItem[] = [
      {
        label: '待审箱',
        hint: data.pending > 0 ? `待审 ${data.pending > 99 ? '99+' : data.pending}` : undefined,
        icon: Inbox,
        checked: navActive('inbox'),
        run: () => navTo('inbox', lastRead),
      },
    ];
    if (data.hasManagedForums) {
      const reminders = data.moderationReminders?.forums ?? [];
      const actionable = reminders.filter(
        (r) => (r.pending_appeals !== null && r.pending_appeals > 0) || Boolean(r.degraded_reason),
      );
      if (actionable.length > 0) {
        for (const r of actionable) {
          items.push({
            label: `${forumTitle(r.forum_name)} 官方申诉`,
            hint: r.pending_appeals !== null ? `${r.pending_appeals}` : '稍后重试',
            icon: Scale,
            run: () => workspace.openForum(r.fid, r.forum_name, 'appeals'),
          });
        }
      } else {
        const first = data.managed[0];
        if (first) {
          items.push({
            label: '官方申诉',
            icon: Scale,
            run: () => workspace.openForum(first.fid, first.fname, 'appeals'),
          });
        }
      }
    }
    items.push(
      {
        label: '规则与巡检',
        icon: ScanSearch,
        checked: navActive('rules'),
        separated: true,
        run: () => navTo('rules', lastRead),
      },
      {
        label: '批量与循封',
        icon: Repeat,
        checked: navActive('batch'),
        run: () => navTo('batch', lastRead),
      },
    );
    if (data.hasManagedForums) {
      const primary = data.managed[0];
      if (primary) {
        items.push({
          label: '贴吧官方吧务后台',
          hint: '↗',
          icon: ExternalLink,
          separated: true,
          run: () =>
            openWebUrl(
              webUrl.bawuIndex(primary.fname),
              primary.managed_by_account_id ?? undefined,
              `${forumTitle(primary.fname)} 吧务后台`,
            ),
        });
      }
    }
    openMenu(event, items);
  }

  function openAccountMenu(event: MouseEvent) {
    const items: MenuItem[] = [];
    if (data.accounts.value.length > 1) {
      for (const acc of data.accounts.value) {
        items.push({
          label: acc.label || displayName(acc),
          hint: acc.is_svip ? 'SVIP' : undefined,
          avatar: { src: acc.avatar_url, name: displayName(acc) },
          checked: acc.id === account?.id,
          run: () => void switchAccount(acc),
        });
      }
    }
    // 手机端从底栏「我的」进入；桌面端没有底栏，收在账号菜单里
    items.push(
      {
        label: '我的收藏',
        icon: Bookmark,
        separated: items.length > 0,
        run: () => workspace.openPage('bookmarks'),
      },
      { label: '浏览历史', icon: History, run: () => workspace.openPage('history') },
    );
    items.push({
      label: '逛吧过滤规则',
      icon: Filter,
      separated: true,
      run: () => {
        ui.rulesScope = 'browse_control';
        workspace.openPage('rules');
      },
    });
    items.push({
      label: ui.resolvedTheme === 'dark' ? '切换到浅色外观' : '切换到深色外观',
      icon: ui.resolvedTheme === 'dark' ? Sun : Moon,
      run: () => ui.setTheme(ui.resolvedTheme === 'dark' ? 'light' : 'dark'),
    });
    items.push({
      label: '设置',
      icon: Settings,
      checked: navActive('settings'),
      run: () => navTo('settings', lastRead),
    });
    items.push({
      label: '账号管理',
      icon: UserCog,
      run: () => workspace.openSettings('accounts'),
    });
    items.push({
      label: '添加账号',
      icon: LogIn,
      run: () => ui.openLogin(),
    });
    if (connection.mode === 'cloud' && connection.health?.auth_required) {
      items.push({
        label: '退出登录',
        icon: LogOut,
        danger: true,
        separated: true,
        run: async () => {
          const { ok } = await ui.ask({
            title: '退出当前访问会话？',
            body: '退出后需要重新输入访问密码才能连回这个服务。',
            okLabel: '退出登录',
            danger: true,
          });
          if (ok) void connection.logout();
        },
      });
    }
    openMenu(event, items);
  }
</script>

<header
  class="@container relative z-50 flex h-[calc(3.5rem+env(safe-area-inset-top,0px))] shrink-0 items-center gap-3 border-b border-line bg-panel pt-[env(safe-area-inset-top,0px)] pr-[max(0.875rem,env(safe-area-inset-right,0px))] pl-[max(0.875rem,env(safe-area-inset-left,0px))] select-none max-[1100px]:gap-2 max-[1100px]:pr-[max(0.625rem,env(safe-area-inset-right,0px))] max-[1100px]:pl-[max(0.625rem,env(safe-area-inset-left,0px))]"
>
  <nav aria-label="快捷导航" data-testid="topbar-nav" class="flex min-w-0 flex-1 items-center gap-2.5 @[1200px]:gap-3">
    <!-- Left: Sidebar Toggle + Brand -->
    <div class="flex shrink-0 items-center gap-1.5">
      <button
        type="button"
        class="btn btn-quiet btn-icon size-9 text-ink-2 hover:text-ink"
        data-testid="sidebar-toggle"
        aria-expanded={sidebarOpen}
        aria-controls="app-sidebar"
        aria-label={sidebarOpen ? '收起导航栏' : '展开导航栏'}
        title="贴吧列表（{modKey}+B / [）"
        onclick={() => ui.toggleSidebar()}
      >
        <MenuIcon size={18} />
      </button>
      <button
        type="button"
        class="flex h-9 shrink-0 items-center gap-2 rounded-lg px-2 text-left transition-colors hover:bg-hover @max-[900px]:px-1.5"
        data-testid="nav-item-home"
        aria-label="贴吧 Prime 首页"
        aria-current={navActive('home') ? 'page' : undefined}
        title="返回逛贴首页"
        onclick={() => navTo('home', lastRead)}
      >
        <img src="./favicon.svg" alt="" class="size-6 shrink-0" width="24" height="24" />
        <span class="whitespace-nowrap text-[15px] font-semibold tracking-tight text-ink @max-[900px]:hidden">贴吧 Prime</span>
      </button>
    </div>

    <!-- Center: Single Global Search Box with [某吧 ×] Scope Pill -->
    <div class="mx-auto flex min-w-0 flex-1 justify-center px-2 @max-[1100px]:px-0">
      <div
        class="flex h-9 w-full max-w-[440px] min-w-0 items-center gap-1.5 overflow-hidden rounded-full border border-line bg-sunken/70 px-3 text-sm text-ink-3 transition-colors hover:border-line-strong hover:bg-panel hover:text-ink-2 @max-[980px]:px-2"
      >
        <Search size={15} class="shrink-0" />
        {#if data.searchForumScope}
          <span
            class="inline-flex shrink-0 items-center gap-1 rounded-full bg-accent-soft px-2 py-0.5 text-[11px] font-medium text-accent-text"
            data-testid="topbar-scope-pill"
          >
            <span class="max-w-[96px] truncate @max-[1120px]:max-w-[68px]">{data.searchForumScope.fname}吧</span>
            <button
              type="button"
              class="rounded-full p-0.5 hover:bg-accent/15"
              aria-label="取消贴吧限定，切回全站搜索"
              onclick={(e) => {
                e.stopPropagation();
                data.setSearchForumScope(null);
              }}
            >
              <X size={10} />
            </button>
          </span>
        {/if}
        <button
          type="button"
          class="flex min-w-0 flex-1 items-center gap-2 text-left text-[13px]"
          data-testid="open-palette-btn"
          aria-label="搜索贴吧、帖子、用户"
          title="搜索贴吧、帖子、用户（{modKey} K）"
          onclick={() => (ui.paletteOpen = true)}
        >
          <span class="min-w-0 flex-1 truncate">
            {data.searchForumScope ? `搜索${data.searchForumScope.fname}吧内帖子…` : '搜索贴吧、帖子、用户'}
          </span>
          <span class="kbd shrink-0 text-[11px] @max-[1180px]:hidden">{modKey} K</span>
        </button>
        <button
          type="button"
          class="inline-flex h-6 shrink-0 items-center gap-1 rounded-full px-2 text-[11px] font-medium whitespace-nowrap transition-colors @max-[1120px]:px-1.5 {navActive('search')
            ? 'bg-accent-soft text-accent-text'
            : 'text-ink-2 hover:bg-hover hover:text-accent-text'}"
          data-testid="topbar-full-search-btn"
          aria-current={navActive('search') ? 'page' : undefined}
          aria-label={data.searchForumScope ? '搜本吧' : '全站搜'}
          title={data.searchForumScope ? '在当前贴吧内搜索' : '打开完整搜索页'}
          onclick={(e) => {
            e.stopPropagation();
            workspace.openPage('search');
          }}
        >
          <span class="@max-[1120px]:hidden">{data.searchForumScope ? '搜本吧' : '全站搜'}</span>
          <ScanSearch size={13} class="hidden @max-[1120px]:block" />
        </button>
      </div>
    </div>

    <!-- Right Cluster -->
    <div class="flex shrink-0 items-center gap-1">
      <button
        type="button"
        class="btn btn-quiet btn-icon hidden size-9 text-ink-2 hover:text-ink md:inline-flex"
        data-testid="desktop-refresh-btn"
        aria-label="刷新当前页"
        title="刷新当前页 ({modKey}+R)"
        onclick={handleDesktopRefresh}
      >
        <RefreshCw size={15} class={refreshing ? 'animate-spin text-accent-text' : ''} />
      </button>

      <button
        type="button"
        class="btn btn-quiet relative h-9 gap-1.5 px-2.5 text-[13px] whitespace-nowrap {navActive('messages')
          ? 'bg-accent-soft font-medium text-accent-text'
          : 'text-ink-2 hover:text-ink'}"
        data-testid="nav-item-messages"
        aria-label="消息"
        aria-current={navActive('messages') ? 'page' : undefined}
        title="消息"
        onclick={() => navTo('messages', lastRead)}
      >
        <Bell size={16} />
        <span class="@max-[1080px]:hidden">消息</span>
        {#if hasUnread}
          <span
            class="absolute top-1 left-6 size-2 rounded-full bg-accent ring-2 ring-panel @max-[1080px]:left-auto @max-[1080px]:right-1.5"
            data-testid="nav-badge-messages"
            aria-label="有未读消息"
          ></span>
        {/if}
      </button>

      {#if showModTools}
        <button
          type="button"
          class="btn btn-quiet relative h-9 gap-1.5 px-2.5 text-[13px] whitespace-nowrap {navActive('inbox') ||
          navActive('rules') ||
          navActive('batch')
            ? 'bg-accent-soft font-medium text-accent-text'
            : 'text-ink-2 hover:text-ink'}"
          data-testid="topbar-mod-menu-btn"
          aria-current={navActive('inbox') || navActive('rules') || navActive('batch') ? 'page' : undefined}
          aria-expanded="false"
          aria-label="吧务工具"
          title="吧务工具"
          onclick={openModMenu}
        >
          <ShieldCheck size={16} />
          <span class="@max-[1080px]:hidden">吧务</span>
          <ChevronDown size={13} class="text-ink-3 @max-[1080px]:hidden" />
        </button>
      {/if}

      <button
        type="button"
        class="btn btn-quiet btn-icon size-9 @max-[980px]:hidden {workspace.split ? 'bg-press text-ink' : 'text-ink-2 hover:text-ink'}"
        aria-pressed={workspace.split}
        aria-label="左右分屏"
        title={workspace.split ? '收起右侧，恢复单栏' : '把页面并排放在左右两侧'}
        onclick={() => workspace.toggleSplit()}
      >
        <Columns2 size={16} />
      </button>

      <button
        type="button"
        class="btn btn-quiet h-9 gap-1.5 px-2.5 text-[13px] whitespace-nowrap {ui.assistantOpen
          ? 'bg-accent-soft font-medium text-accent-text'
          : 'text-ink-2 hover:text-ink'}"
        aria-pressed={ui.assistantOpen}
        aria-label="AI 助手"
        title="AI 助手（{modKey} J）"
        onclick={() => {
          ui.assistantOpen = !ui.assistantOpen;
        }}
      >
        <Sparkles size={15} />
        <span class="@max-[1240px]:hidden">助手</span>
      </button>

      {#if account}
        <button
          type="button"
          class="ml-0.5 flex h-9 items-center gap-1.5 rounded-full px-1.5 pr-2 transition-colors hover:bg-hover"
          data-testid="account-menu-btn"
          aria-expanded="false"
          aria-label="账号菜单"
          title={account.label || displayName(account)}
          onclick={openAccountMenu}
        >
          <Avatar src={account.avatar_url} name={displayName(account)} seed={account.id} size={26} />
          {#if account.is_svip}
            <span class="svip-badge" data-testid="topbar-svip-badge">SVIP</span>
          {/if}
          <ChevronDown size={13} class="text-ink-3" />
        </button>
      {:else}
        <button
          type="button"
          class="btn btn-primary ml-1 h-8 px-3 text-xs whitespace-nowrap"
          data-testid="topbar-login-btn"
          onclick={() => ui.openLogin()}
        >
          登录
        </button>
        <button
          type="button"
          class="btn btn-quiet btn-icon size-9 text-ink-2 hover:text-ink"
          data-testid="nav-item-settings"
          aria-label="设置"
          aria-current={navActive('settings') ? 'page' : undefined}
          title="设置"
          onclick={() => navTo('settings', lastRead)}
        >
          <Settings size={16} />
        </button>
      {/if}
    </div>
  </nav>
</header>
