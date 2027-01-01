<script lang="ts">
  import { flushSync, untrack } from 'svelte';
  import { openMobileDeepLink, openNotification } from '$lib/actions';
  import {
    isImeComposing,
    isTextEditableElement,
    keepFocusedInputInView,
    lockScrollBleed,
  } from '$lib/utils/keyboard';
  import { desktop } from '$lib/desktop-bridge';
  import { listenToDesktop } from '$lib/desktop-events';
  import { mobile } from '$lib/mobile-bridge';
  import LazyView from '$lib/components/shell/LazyView.svelte';
  import MobileBar from '$lib/components/shell/MobileBar.svelte';
  import ProgressStrip from '$lib/components/shell/ProgressStrip.svelte';
  import Sidebar from '$lib/components/shell/Sidebar.svelte';
  import TabStrip from '$lib/components/shell/TabStrip.svelte';
  import Topbar from '$lib/components/shell/Topbar.svelte';
  import WebPane from '$lib/components/shell/WebPane.svelte';
  import AskDialog from '$lib/components/ui/AskDialog.svelte';
  import ClipboardLinkPill from '$lib/components/ui/ClipboardLinkPill.svelte';
  import Menu from '$lib/components/ui/Menu.svelte';
  import Toasts from '$lib/components/ui/Toasts.svelte';
  import { extractWebDeepLink } from '$lib/stores/deeplink.svelte';
  import { assistant } from '$lib/stores/assistant.svelte';
  import { BackStack } from '$lib/stores/back-stack';
  import { browse } from '$lib/stores/browse.svelte';
  import { connection } from '$lib/stores/connection.svelte';
  import { data } from '$lib/stores/data.svelte';
  import { events } from '$lib/stores/events';
  import { readingPrefs } from '$lib/stores/prefs.svelte';
  import { swrCache } from '$lib/stores/swr-cache';
  import { ui } from '$lib/stores/ui.svelte';
  import { updateStore } from '$lib/stores/update.svelte';
  import { workspace, type Tab } from '$lib/stores/workspace.svelte';
  import { triggerActivePullRefresh } from '$lib/utils/refresh';
  import HomeView from '$lib/views/HomeView.svelte';

  const DRAWER_WIDTH = 400;
  const modKey = /mac|iphone|ipad/i.test(navigator.platform) ? '⌘' : 'Ctrl';

  const loadForumView = () => import('$lib/views/ForumView.svelte');
  /** 帖子页模块到位后手机顶栏才交给它；加载中或加载失败时仍保留通用顶栏的返回键 */
  let threadViewReady = $state(false);
  const loadThreadView = () =>
    import('$lib/views/ThreadView.svelte').then((mod) => {
      threadViewReady = true;
      return mod;
    });
  /** 话题页自带沉浸式顶栏，同样等模块到位后再收起通用顶栏 */
  let topicViewReady = $state(false);
  const loadHotTopicView = () =>
    import('$lib/views/HotTopicView.svelte').then((mod) => {
      topicViewReady = true;
      return mod;
    });
  const loadInboxView = () => import('$lib/views/InboxView.svelte');
  const loadMessagesView = () => import('$lib/views/MessagesView.svelte');
  const loadRulesView = () => import('$lib/views/RulesView.svelte');
  const loadRulesAdvancedView = () => import('$lib/views/RulesAdvancedView.svelte');
  const loadBatchView = () => import('$lib/views/BatchView.svelte');
  const loadSettingsView = () => import('$lib/views/SettingsView.svelte');
  const loadSearchView = () => import('$lib/views/SearchView.svelte');
  const loadForumsHubView = () => import('$lib/views/ForumsHubView.svelte');
  const loadMineView = () => import('$lib/views/MineView.svelte');
  const loadBookmarksView = () => import('$lib/views/BookmarksView.svelte');
  const loadHistoryView = () => import('$lib/views/HistoryView.svelte');
  const loadModHubView = () => import('$lib/views/ModHubView.svelte');
  const loadAssistantDrawer = () => import('$lib/components/assistant/AssistantDrawer.svelte');
  const loadProfileDrawer = () => import('$lib/components/profile/ProfileDrawer.svelte');
  const loadDeleteDialog = () => import('$lib/components/overlays/DeleteDialog.svelte');
  const loadSweepDialog = () => import('$lib/components/overlays/SweepDialog.svelte');
  const loadBindForumDialog = () => import('$lib/components/overlays/BindForumDialog.svelte');
  const loadThreadBumpModal = () => import('$lib/components/browse/ThreadBumpModal.svelte');
  const loadConnectionForm = () => import('$lib/components/settings/ConnectionForm.svelte');
  const loadExternalUrlModal = () => import('$lib/components/overlays/ExternalUrlModal.svelte');
  const loadFirstRunDisclaimer = () => import('$lib/components/overlays/FirstRunDisclaimerModal.svelte');
  const loadLoginDialog = () => import('$lib/components/settings/LoginDialog.svelte');
  const loadInspectItemModal = () => import('$lib/components/rules/InspectItemModal.svelte');
  const loadLightbox = () => import('$lib/components/overlays/Lightbox.svelte');
  const loadCommandPalette = () => import('$lib/components/shell/CommandPalette.svelte');

  const DISCLAIMER_KEY = 'tieba_prime_disclaimer_v1';
  function needsFirstRunDisclaimer(): boolean {
    try {
      return localStorage.getItem(DISCLAIMER_KEY) !== 'accepted';
    } catch {
      return false;
    }
  }
  let showDisclaimer = $state(needsFirstRunDisclaimer());

  /** 哪一代登录已经把数据拉起来了；退出、过期、换服务器后代次变化，受保护的界面随之整体卸下 */
  let bootedFor = $state(-1);
  let startupDeepLinksDrained = $state(false);
  const inside = $derived(bootedFor === connection.generation && connection.status !== 'locked');
  let lastRead = $state('home');
  /** 打开过的标签保持挂载，切回来时滚动位置和编辑内容都还在 */
  let mounted = $state<string[]>([]);
  let workEl = $state<HTMLElement>();
  let dragging = $state(false);
  const backStack = new BackStack(
    () => flushSync(() => inside ? workspace.back() : ui.dismissTop()),
    () => (inside && workspace.inForumModeration) ||
      (workspace.mobileNavigation && (ui.canDismiss || (inside && workspace.activeId !== 'home'))),
  );

  const inMobileThread = $derived(ui.mobile && workspace.active.kind === 'thread');
  const inMobileTopic = $derived(ui.mobile && workspace.active.kind === 'topic');
  /** 移动端软键盘弹起时（Android adjustResize 或 iOS visualViewport 缩窄视口）隐藏底部导航栏，避免被顶到键盘上方挤占表单/聊天区域 */
  let editableFocused = $state(false);
  let baseMobileHeight = $state(typeof window !== 'undefined' ? window.innerHeight : 800);
  const mobileKeyboardOpen = $derived(
    ui.mobile &&
      (ui.imeOpen ||
        (editableFocused &&
          (ui.viewportHeight < 520 ||
            (baseMobileHeight > 0 && ui.viewportHeight < baseMobileHeight - 140)))),
  );

  $effect(() => {
    if (typeof window === 'undefined') return;
    const stopFocusScroll = keepFocusedInputInView();
    const syncAll = () => {
      untrack(() => {
        ui.syncViewport();
        const focused = isTextEditableElement(document.activeElement);
        const vv = window.visualViewport;
        const vvHeight = vv ? vv.height : window.innerHeight;
        const imeInset = Math.max(0, Math.round(window.innerHeight - vvHeight));
        if (window.innerWidth < 768 && !focused && imeInset <= 120 && window.innerHeight > baseMobileHeight) {
          baseMobileHeight = window.innerHeight;
        }
        if (editableFocused !== focused) editableFocused = focused;
      });
    };
    const onBlur = () => {
      // 延迟一帧，兼容焦点在相邻输入框之间切换而不闪烁底栏
      requestAnimationFrame(syncAll);
    };
    const vv = window.visualViewport;
    const coarseMq =
      typeof window.matchMedia === 'function' ? window.matchMedia('(pointer: coarse)') : null;
    syncAll();
    // 从后台回到前台时主动同步视口并触发一次重绘，避免部分 Android WebView 恢复后停在上一次画面/白屏
    let resumeRaf = 0;
    const onResumeVisible = () => {
      if (document.visibilityState !== 'visible') return;
      syncAll();
      if (resumeRaf) cancelAnimationFrame(resumeRaf);
      resumeRaf = requestAnimationFrame(() => {
        resumeRaf = 0;
        syncAll();
        const root = document.getElementById('app');
        if (root) {
          root.style.transform = 'translateZ(0)';
          void root.offsetHeight;
          requestAnimationFrame(() => {
            root.style.transform = '';
          });
        }
      });
    };
    document.addEventListener('visibilitychange', onResumeVisible);
    document.addEventListener('focusin', syncAll, true);
    document.addEventListener('focusout', onBlur, true);
    window.addEventListener('resize', syncAll);
    vv?.addEventListener('resize', syncAll);
    vv?.addEventListener('scroll', syncAll);
    coarseMq?.addEventListener?.('change', syncAll);
    return () => {
      stopFocusScroll();
      if (resumeRaf) cancelAnimationFrame(resumeRaf);
      document.removeEventListener('visibilitychange', onResumeVisible);
      document.removeEventListener('focusin', syncAll, true);
      document.removeEventListener('focusout', onBlur, true);
      window.removeEventListener('resize', syncAll);
      vv?.removeEventListener('resize', syncAll);
      vv?.removeEventListener('scroll', syncAll);
      coarseMq?.removeEventListener?.('change', syncAll);
    };
  });

  function viewTestId(tab: Tab): string {
    if (tab.kind === 'home') return 'view-home';
    if (tab.kind === 'forum') return 'view-forum';
    if (tab.kind === 'thread') return 'view-thread';
    if (tab.kind === 'web') return 'view-web';
    if (tab.kind === 'topic') return 'view-topic';
    return `view-${tab.page}`;
  }

  $effect(() => {
    connection.onReady = () => {
      if (bootedFor === connection.generation) data.refresh();
      else {
        bootedFor = connection.generation;
        data.boot();
        updateStore.initAutoUpdateCheck();
      }
    };
    connection.onEnd = (reason) => {
      ui.endSession();
      assistant.endSession(reason === 'leave');
      browse.reset(reason === 'leave');
      if (reason === 'leave') workspace.reset();
    };
    const offs = [
      listenToDesktop(),
      events.on('native_notify', (note) => {
        const link = note.deep_link as Record<string, unknown> | null;
        ui.toast(
          note.body ? `${note.title}：${note.body}` : note.title,
          'info',
          link ? { label: '查看', run: () => openNotification(link) } : undefined,
        );
        if (!document.hidden && document.hasFocus()) return;
        const sent = mobile.available
          ? mobile.notify(note.title, note.body, link, note.sound)
          : desktop.notify(note.title, note.body, link, note.sound);
        void sent.catch(() => {});
      }),
    ];
    untrack(() => void connection.start());
    return () => offs.forEach((off) => off());
  });

  $effect(() => {
    const visible = [workspace.left, workspace.right].filter((id): id is string => id !== null);
    const ids = new Set(workspace.tabs.map((t) => t.id));
    untrack(() => {
      const kept = mounted.filter((id) => ids.has(id) && !visible.includes(id));
      const next = [...kept, ...visible];
      if (ui.mobile && next.length > 4) {
        mounted = next.slice(-4);
      } else {
        mounted = next;
      }
    });
  });
  $effect(() => {
    if (workspace.active.kind !== 'page') lastRead = workspace.activeId;
  });
  $effect(() => {
    void [JSON.stringify(workspace.tabs), workspace.left, workspace.navStack.join()];
    const timer = setTimeout(() => workspace.persist(), 400);
    return () => clearTimeout(timer);
  });
  // 手机屏幕放不下分屏
  $effect(() => {
    if (ui.mobile && workspace.split) untrack(() => workspace.unsplit());
  });
  $effect(() => untrack(() => backStack.listen()));
  $effect(() => backStack.sync());

  let fontHudText = $state<string | null>(null);
  let fontHudTimer: ReturnType<typeof setTimeout> | null = null;

  function showFontHud(text: string) {
    fontHudText = text;
    if (fontHudTimer) clearTimeout(fontHudTimer);
    fontHudTimer = setTimeout(() => {
      fontHudText = null;
      fontHudTimer = null;
    }, 1100);
  }

  $effect(() => {
    void [readingPrefs.uiScale, readingPrefs.fontSize];
    readingPrefs.applyToDocument();
  });

  // 登录后趁空闲后台预热消息中心缓存，让首次点开「消息」也能 0ms 秒开
  $effect(() => {
    if (!inside) return;
    const accountId = data.defaultAccount?.id ?? '';
    if (!accountId) return;
    let idleId: number | null = null;
    const timer = setTimeout(() => {
      const run = () => {
        if (swrCache.scope !== accountId) return;
        void swrCache.prewarmMessages(accountId, {
          loadSummary: () => data.loadMessageSummary({ accountId }),
        });
      };
      if (typeof requestIdleCallback === 'function') {
        idleId = requestIdleCallback(run, { timeout: 2000 });
      } else {
        run();
      }
    }, 1500);
    return () => {
      clearTimeout(timer);
      if (idleId !== null && typeof cancelIdleCallback === 'function') {
        cancelIdleCallback(idleId);
      }
    };
  });

  // 首次运行免责声明关闭且会话就绪后，统一消费原生冷启动深链与 Web URL (?open= / #/p/<tid>)
  let queuedHotDeepLink = $state<string | null>(null);
  $effect(() => {
    if (!inside || showDisclaimer) return;
    if (queuedHotDeepLink) {
      const next = queuedHotDeepLink;
      queuedHotDeepLink = null;
      untrack(() => openMobileDeepLink(next));
    }
    if (startupDeepLinksDrained) return;
    startupDeepLinksDrained = true;
    untrack(() => {
      let dispatched = false;
      const syncLink = mobile.consumePendingDeepLink();
      if (syncLink) {
        dispatched = true;
        openMobileDeepLink(syncLink);
      }
      if (mobile.available) {
        void mobile.takePendingDeepLink().then((res) => {
          if (res.deepLink) {
            openMobileDeepLink(res.deepLink);
          } else if (!dispatched && typeof window !== 'undefined') {
            const webLink = extractWebDeepLink(window.location);
            if (webLink) openMobileDeepLink(webLink);
          }
        });
      } else if (!dispatched && typeof window !== 'undefined') {
        const webLink = extractWebDeepLink(window.location);
        if (webLink) openMobileDeepLink(webLink);
      }
    });
  });

  // 监听原生热启动事件：实时接管 onNewIntent / ACTION_SEND / ACTION_PROCESS_TEXT
  $effect(() => {
    if (typeof window === 'undefined') return;
    const off = mobile.onDeepLink((raw) => {
      if (inside && !showDisclaimer) openMobileDeepLink(raw);
      else queuedHotDeepLink = raw;
    });
    return off;
  });

  // 官方 App 同款双指捏合（及触控板 Ctrl+双指缩放）实时切换 4 档总体显示大小
  $effect(() => {
    if (!inside || typeof window === 'undefined') return;
    let pinchAnchor = 0;
    let wheelAccum = 0;
    let wheelResetTimer: ReturnType<typeof setTimeout> | null = null;

    const touchDist = (touches: TouchList) =>
      Math.hypot(touches[0].clientX - touches[1].clientX, touches[0].clientY - touches[1].clientY);

    const onTouchStart = (e: TouchEvent) => {
      if (ui.lightbox || e.touches.length !== 2) {
        pinchAnchor = 0;
        return;
      }
      if (e.cancelable) e.preventDefault();
      pinchAnchor = touchDist(e.touches);
    };

    const onTouchMove = (e: TouchEvent) => {
      if (ui.lightbox || e.touches.length !== 2) {
        pinchAnchor = 0;
        return;
      }
      if (e.cancelable) e.preventDefault();
      if (pinchAnchor <= 0) {
        pinchAnchor = touchDist(e.touches);
        return;
      }
      const dist = touchDist(e.touches);
      const ratio = dist / pinchAnchor;
      const diff = dist - pinchAnchor;
      if (ratio >= 1.18 || diff >= 34) {
        const res = readingPrefs.stepFontSize(1);
        showFontHud(res.toast);
        pinchAnchor = dist;
      } else if (ratio <= 0.84 || diff <= -34) {
        const res = readingPrefs.stepFontSize(-1);
        showFontHud(res.toast);
        pinchAnchor = dist;
      }
    };

    const onTouchEnd = (e: TouchEvent) => {
      if (e.touches.length < 2) pinchAnchor = 0;
    };

    const onWheel = (e: WheelEvent) => {
      if (!e.ctrlKey || ui.lightbox) return;
      e.preventDefault();
      wheelAccum += e.deltaY;
      if (wheelResetTimer) clearTimeout(wheelResetTimer);
      wheelResetTimer = setTimeout(() => {
        wheelAccum = 0;
      }, 240);
      if (Math.abs(wheelAccum) >= 42) {
        const res = readingPrefs.stepFontSize(wheelAccum < 0 ? 1 : -1);
        showFontHud(res.toast);
        wheelAccum = 0;
      }
    };

    window.addEventListener('touchstart', onTouchStart, { passive: false });
    window.addEventListener('touchmove', onTouchMove, { passive: false });
    window.addEventListener('touchend', onTouchEnd, { passive: true });
    window.addEventListener('touchcancel', onTouchEnd, { passive: true });
    window.addEventListener('wheel', onWheel, { passive: false });
    return () => {
      window.removeEventListener('touchstart', onTouchStart);
      window.removeEventListener('touchmove', onTouchMove);
      window.removeEventListener('touchend', onTouchEnd);
      window.removeEventListener('touchcancel', onTouchEnd);
      window.removeEventListener('wheel', onWheel);
      if (wheelResetTimer) clearTimeout(wheelResetTimer);
      if (fontHudTimer) {
        clearTimeout(fontHudTimer);
        fontHudTimer = null;
      }
    };
  });

  // 桌面壳的真实网页始终跟着这份布局走；抽屉浮在上面时只让出被盖住的宽度
  $effect(() => {
    if (!desktop.available) return;
    const live = workspace.liveWeb;
    const rect = workspace.webRect;
    if (live && rect) {
      const covered =
        ui.drawerOpen && !ui.dockDrawer ? Math.max(0, rect.x + rect.width - (ui.width - DRAWER_WIDTH)) : 0;
      desktop.syncViewport({ activeWebTabId: live.webId, contentRect: { ...rect }, rightDrawerWidth: covered });
      return;
    }
    desktop.syncViewport({
      activeWebTabId: null,
      contentRect: { x: 0, y: 0, width: 0, height: 0 },
      rightDrawerWidth: 0,
    });
  });

  // 进入主界面后趁空闲把常用页面模块取回来，首次切页和点帖不用再等；整个会话只做一次
  let preloaded = false;
  $effect(() => {
    if (!inside || preloaded) return;
    const run = () => {
      preloaded = true;
      const loaders = [
        loadThreadView,
        loadForumView,
        loadHotTopicView,
        loadProfileDrawer,
        loadSearchView,
        loadMessagesView,
        loadBookmarksView,
        loadHistoryView,
        loadModHubView,
        loadSettingsView,
        loadInboxView,
        loadRulesView,
        loadBatchView,
      ];
      for (const load of loaders) void load().catch(() => {});
    };
    if (typeof requestIdleCallback === 'function') {
      const id = requestIdleCallback(run, { timeout: 1500 });
      return () => cancelIdleCallback(id);
    }
    const timer = setTimeout(run, 600);
    return () => clearTimeout(timer);
  });

  function isEditableTarget(target: EventTarget | null): boolean {
    if (!(target instanceof HTMLElement)) return false;
    const tag = target.tagName;
    if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT') return true;
    return target.isContentEditable || target.getAttribute('contenteditable') === 'true';
  }

  function onkeydown(event: KeyboardEvent) {
    const mod = event.metaKey || event.ctrlKey;
    if (
      inside &&
      !ui.mobile &&
      !ui.hasLayer &&
      !ui.canDismiss &&
      !event.altKey &&
      !event.shiftKey &&
      ((!mod && event.key === 'F5') || (mod && event.key.toLowerCase() === 'r'))
    ) {
      if (triggerActivePullRefresh()) {
        event.preventDefault();
        return;
      }
    }
    if (mod && !event.altKey) {
      if (event.key === '=' || event.key === '+') {
        event.preventDefault();
        const next = readingPrefs.stepUiScale(1);
        ui.toast(`界面缩放 ${next}%`, 'info');
        return;
      }
      if (event.key === '-' || event.key === '_') {
        event.preventDefault();
        const next = readingPrefs.stepUiScale(-1);
        ui.toast(`界面缩放 ${next}%`, 'info');
        return;
      }
      if (!event.shiftKey && event.key === '0') {
        event.preventDefault();
        readingPrefs.resetUiScale();
        ui.toast('界面缩放已重置为 100%', 'info');
        return;
      }
    }
    if (mod && !event.shiftKey && !event.altKey && inside) {
      const key = event.key.toLowerCase();
      if (key === 'k') {
        event.preventDefault();
        if (ui.paletteOpen) ui.paletteOpen = false;
        else if (!ui.hasLayer) ui.paletteOpen = true;
        return;
      }
      if (key === 'j') {
        event.preventDefault();
        if (ui.hasLayer) return;
        ui.assistantOpen = !ui.assistantOpen;
        return;
      }
      if (key === 'b' && !ui.mobile) {
        event.preventDefault();
        if (ui.hasLayer && !ui.sidebarDrawerOpen) return;
        ui.toggleSidebar();
        return;
      }
    }
    if (
      !mod &&
      !event.altKey &&
      !event.shiftKey &&
      event.key === '[' &&
      inside &&
      !ui.mobile &&
      !isEditableTarget(event.target)
    ) {
      if (ui.hasLayer && !ui.sidebarDrawerOpen) return;
      event.preventDefault();
      ui.toggleSidebar();
      return;
    }
    if (event.key === 'Escape' && !event.defaultPrevented && !isImeComposing(event) && inside) {
      // 严格 LIFO：顶层模态 -> 右侧抽屉 -> 底层页面子视图 / 侧栏抽屉
      if (ui.drawerOnTop && !ui.profileBasicInfoOpen && !ui.lightbox && !ui.asking) {
        event.preventDefault();
        ui.closeDrawer();
        return;
      }
      if (ui.topLayerId === 'sidebar-drawer' || (ui.layerCount === 1 && ui.sidebarDrawerOpen)) {
        event.preventDefault();
        ui.closeSidebarDrawer();
        requestAnimationFrame(() => document.querySelector<HTMLElement>('[data-testid="sidebar-toggle"]')?.focus());
        return;
      }
      if (ui.hasLayer) {
        return;
      }
      if (ui.drawerOpen) {
        event.preventDefault();
        ui.closeDrawer();
      }
    }
  }

  function dragSplit(event: PointerEvent) {
    if (!dragging || !workEl) return;
    const box = workEl.getBoundingClientRect();
    workspace.setRatio((event.clientX - box.left) / box.width);
  }

  const paneStyle = (id: string): string => {
    const side = workspace.sideOf(id);
    if (!workspace.split) return 'left:0;right:0';
    const at = `${workspace.ratio * 100}%`;
    return side === 'left' ? `left:0;width:${at}` : `left:${at};right:0`;
  };
</script>

<svelte:document bind:fullscreenElement={ui.fullscreenElement} />
<svelte:window bind:innerWidth={ui.width} bind:innerHeight={ui.height} {onkeydown} />

{#if !inside}
  <main class="flex h-full items-center justify-center pt-[max(1.25rem,env(safe-area-inset-top,0px))] pr-[max(1.25rem,env(safe-area-inset-right,0px))] pb-[max(1.25rem,env(safe-area-inset-bottom,0px))] pl-[max(1.25rem,env(safe-area-inset-left,0px))]">
    {#if connection.status === 'connecting'}
      <div class="flex flex-col items-center gap-4 text-center" role="status" aria-live="polite">
        <div class="relative flex size-16 items-center justify-center">
          <span class="absolute inset-0 rounded-[22px] bg-accent/15 motion-safe:animate-ping [animation-duration:2.2s]"></span>
          <img
            src="./favicon.svg"
            alt="贴吧 Prime"
            class="relative size-14 rounded-[18px] shadow-pop motion-safe:animate-pulse"
            width="56"
            height="56"
          />
        </div>
        <div class="space-y-1">
          <p class="text-sm font-medium text-ink">贴吧 Prime</p>
          <p class="text-xs text-ink-3">{connection.mode === 'local' ? '正在准备本地服务…' : '正在连接服务…'}</p>
        </div>
      </div>
    {:else}
      <div class="card w-full max-w-sm p-6">
        <img src="./favicon.svg" alt="" class="size-10" />
        <h1 class="mt-4 text-xl font-semibold">{connection.status === 'locked' ? '登录贴吧 Prime' : '还没有连上服务'}</h1>
        <p class="mt-1 mb-5 text-sm text-ink-3">
          {connection.status === 'locked'
            ? connection.mode === 'local'
              ? '当前本机服务需要访问令牌，请输入令牌或重新连接本机服务。'
              : '这个服务器设置了访问密码。'
            : `${connection.error ? `${connection.error}。` : ''}正在自动重试，也可以换一种连接方式。`}
        </p>
        <LazyView loader={loadConnectionForm} fallback="none" />
        {#if connection.status === 'offline'}<button class="btn mt-4" onclick={() => connection.start()}>立即重试</button>{/if}
      </div>
    {/if}
  </main>
{:else}
  <div class="vv-shell flex h-full pr-[env(safe-area-inset-right,0px)] pl-[env(safe-area-inset-left,0px)]">
    {#if !ui.mobile}<Sidebar />{/if}
    <div class="flex min-w-0 flex-1 flex-col">
      {#if !ui.mobile}
        <Topbar {lastRead} {modKey} />
        <TabStrip />
      {:else if !workspace.inForumModeration && !(inMobileThread && threadViewReady) && !(inMobileTopic && topicViewReady)}
        <MobileBar part="top" />
      {/if}
      <ProgressStrip />
      {#if connection.status !== 'ready'}
        <div class="flex shrink-0 items-center gap-3 border-b border-line bg-warn-soft px-4 py-1.5 text-sm text-warn-text" role="status">
          <span class="min-w-0 flex-1 truncate">
            {connection.status === 'connecting' ? '正在重新连接…' : `连接已断开${connection.error ? `：${connection.error}` : ''}`}
          </span>
          <button class="shrink-0 underline underline-offset-2 pointer-coarse:py-2" onclick={() => connection.start()}>重试</button>
        </div>
      {/if}
      <div bind:this={workEl} class="relative min-h-0 flex-1">
        {#each workspace.tabs.filter((t) => mounted.includes(t.id)) as tab (tab.id)}
          {const side = $derived(workspace.sideOf(tab.id))}
          <main
            class="absolute inset-y-0 overflow-hidden {side
              ? 'z-10'
              : ui.mobile
                ? 'invisible pointer-events-none z-0'
                : 'hidden'}"
            style={paneStyle(tab.id)}
            aria-label={tab.title}
            aria-hidden={!side ? 'true' : undefined}
            data-testid={viewTestId(tab)}
            onpointerdowncapture={() => side && (workspace.side = side)}
            onfocusin={() => side && (workspace.side = side)}
          >
            {#if tab.kind === 'home'}<HomeView />
            {:else if tab.kind === 'forum'}<LazyView loader={loadForumView} props={{ tab }} />
            {:else if tab.kind === 'thread'}<LazyView loader={loadThreadView} props={{ tab }} />
            {:else if tab.kind === 'topic'}<LazyView loader={loadHotTopicView} props={{ tab }} />
            {:else if tab.kind === 'web'}<WebPane {tab} />
            {:else if tab.page === 'inbox'}<LazyView loader={loadInboxView} props={{ focused: workspace.activeId === tab.id }} />
            {:else if tab.page === 'messages'}<LazyView loader={loadMessagesView} props={{ focused: workspace.activeId === tab.id }} />
            {:else if tab.page === 'rules'}<LazyView loader={loadRulesView} />
            {:else if tab.page === 'rules_advanced'}<LazyView loader={loadRulesAdvancedView} />
            {:else if tab.page === 'batch'}<LazyView loader={loadBatchView} />
            {:else if tab.page === 'search'}<LazyView loader={loadSearchView} />
            {:else if tab.page === 'forums'}<LazyView loader={loadForumsHubView} />
            {:else if tab.page === 'mine'}<LazyView loader={loadMineView} />
            {:else if tab.page === 'bookmarks'}<LazyView loader={loadBookmarksView} />
            {:else if tab.page === 'history'}<LazyView loader={loadHistoryView} />
            {:else if tab.page === 'modhub'}<LazyView loader={loadModHubView} />
            {:else}<LazyView loader={loadSettingsView} />{/if}
          </main>
        {/each}
        {#if workspace.split}
          <div
            role="slider"
            tabindex="0"
            aria-label="调整分屏宽度"
            aria-orientation="horizontal"
            aria-valuemin="28"
            aria-valuemax="72"
            aria-valuenow={Math.round(workspace.ratio * 100)}
            class="absolute inset-y-0 z-30 -ml-1 w-2 cursor-col-resize touch-none after:absolute after:inset-y-0 after:left-1 after:w-px after:bg-line-strong hover:after:bg-accent"
            style:left="{workspace.ratio * 100}%"
            onpointerdown={(e) => {
              dragging = true;
              e.currentTarget.setPointerCapture(e.pointerId);
            }}
            onpointermove={dragSplit}
            onpointerup={() => (dragging = false)}
            onpointercancel={() => (dragging = false)}
            ondblclick={() => workspace.setRatio(0.5)}
            onkeydown={(e) => {
              if (e.key === 'ArrowLeft') workspace.setRatio(workspace.ratio - 0.03);
              if (e.key === 'ArrowRight') workspace.setRatio(workspace.ratio + 0.03);
            }}
          ></div>
        {/if}
      </div>
      {#if ui.mobile && !inMobileThread && !mobileKeyboardOpen}<MobileBar part="bottom" />{/if}
    </div>

    {#if ui.drawerOpen}
      {#if ui.mobile}<button class="fixed inset-0 z-[55] animate-[fade_.15s_ease-out] bg-scrim" aria-label="关闭" onclick={() => ui.closeDrawer()} {@attach lockScrollBleed}></button>{/if}
      <aside
        class="vv-drawer border-line bg-panel {ui.mobile
          ? ui.profileQuery !== null && !ui.assistantOpen
            ? 'fixed inset-0 z-[60] h-dvh animate-[slide-in_.18s_ease-out] overflow-hidden'
            : 'fixed inset-x-0 bottom-0 z-[60] h-[90dvh] animate-[sheet-in_.22s_cubic-bezier(.2,.8,.2,1)] overflow-hidden rounded-t-2xl border-t'
          : ui.dockDrawer
            ? 'relative z-[42] shrink-0 border-l'
            : 'fixed inset-y-0 right-0 z-[55] animate-[slide-in_.18s_ease-out] border-l shadow-pop'}"
        style:width={ui.mobile ? undefined : `${ui.profileQuery !== null && !ui.assistantOpen ? 460 : DRAWER_WIDTH}px`}
        style:height={ui.mobile && ui.imeInset > 0 ? 'var(--vvh)' : undefined}
        {@attach lockScrollBleed}
      >
        {#if ui.profileQuery !== null}
          <div class="h-full" hidden={ui.assistantOpen}>
            <LazyView loader={loadProfileDrawer} props={{ query: ui.profileQuery }} />
          </div>
        {/if}
        {#if ui.assistantOpen}
          <LazyView loader={loadAssistantDrawer} />
        {/if}
      </aside>
    {/if}
  </div>
{/if}

<!-- 弹层都挂在最外层：分屏、抽屉、内嵌网页都不会挡住它们 -->
{#if inside}
  {#if ui.deleting}<LazyView loader={loadDeleteDialog} props={{ target: ui.deleting }} fallback="none" />{/if}
  {#if ui.sweeping}<LazyView loader={loadSweepDialog} props={{ detail: ui.sweeping }} fallback="none" />{/if}
  {#if ui.bindingForum}<LazyView loader={loadBindForumDialog} props={{ initial: ui.bindingForum.fname }} fallback="none" />{/if}
  {#if ui.bumpTarget}
    <LazyView
      loader={loadThreadBumpModal}
      props={{ target: ui.bumpTarget, onclose: () => (ui.bumpTarget = null) }}
      fallback="none"
    />
  {/if}
  {#if ui.loginDialog}<LazyView loader={loadLoginDialog} props={{ options: ui.loginDialog, onclose: () => (ui.loginDialog = null) }} fallback="none" />{/if}
  {#if ui.inspectTarget}<LazyView loader={loadInspectItemModal} props={{ target: ui.inspectTarget, onclose: () => (ui.inspectTarget = null) }} fallback="none" />{/if}
  {#if ui.lightbox}<LazyView loader={loadLightbox} props={{ images: ui.lightbox.images, thumbs: ui.lightbox.thumbs, start: ui.lightbox.index }} fallback="none" />{/if}
  {#if ui.paletteOpen}<LazyView loader={loadCommandPalette} fallback="none" />{/if}
{/if}
{#if ui.externalUrlRequest}
  {#key ui.externalUrlRequest.token}
    <LazyView
      loader={loadExternalUrlModal}
      props={{ request: ui.externalUrlRequest, onclose: () => (ui.externalUrlRequest = null) }}
      fallback="none"
    />
  {/key}
{/if}
{#if showDisclaimer && connection.status !== 'connecting'}
  <LazyView
    loader={loadFirstRunDisclaimer}
    props={{ readonly: false, onclose: () => (showDisclaimer = false) }}
    fallback="none"
  />
{/if}
{#if ui.asking}{#key ui.asking}<AskDialog ask={ui.asking} />{/key}{/if}
<Menu />
{#if fontHudText}
  <div
    class="pointer-events-none fixed top-1/2 left-1/2 z-[120] -translate-x-1/2 -translate-y-1/2 rounded-2xl bg-black/78 px-5 py-3 text-[15px] font-medium tracking-wide text-white shadow-xl backdrop-blur-md"
    role="status"
    aria-live="polite"
    data-testid="font-scale-hud"
  >
    {fontHudText}
  </div>
{/if}
{#if inside}<ClipboardLinkPill />{/if}
<Toasts />
