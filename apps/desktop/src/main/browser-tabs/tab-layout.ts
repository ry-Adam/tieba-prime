import type {
  BrowserWindow,
  Clipboard,
  ContextMenuParams,
  Menu as ElectronMenu,
  MenuItemConstructorOptions,
  Session,
  WebContentsView,
} from 'electron';
import {
  isAllowedEmbeddedBaiduHost,
  isBaiduDomain,
  isSafeHttpUrl,
  parseTiebaLink,
} from '../../shared/tieba-url';
import type {
  AccountRole,
  ContextMenuAction,
  ContextMenuPayload,
  DesktopEvent,
  OpenWebTabRequest,
  WebTabInfo,
} from '../../shared/types';
import type { ManagedViewportView } from '../viewport-coordinator';
import { isAllowedEmbeddedSubframeUrl } from './session-utils';
import type { TabRecord } from './types';

export function createViewAdapter(
  id: string,
  view: WebContentsView,
): ManagedViewportView {
  return {
    id,
    setBounds(rect) {
      if (!view.webContents.isDestroyed()) {
        view.setBounds(rect);
      }
    },
    setVisible(visible) {
      if (!view.webContents.isDestroyed()) {
        view.setVisible(visible);
      }
    },
    async captureSnapshot() {
      if (view.webContents.isDestroyed()) {
        return null;
      }
      const image = await view.webContents.capturePage();
      if (image.isEmpty()) {
        return null;
      }
      return image.toDataURL();
    },
    destroy() {
      if (!view.webContents.isDestroyed()) {
        view.webContents.close({ waitForBeforeUnload: false });
      }
    },
  };
}

export function selectTabIdToEvict(
  tabs: Map<string, TabRecord>,
  activeId: string | null,
): string | null {
  let evictId: string | null = null;
  for (const [candidateId, candidate] of tabs) {
    if (candidateId === activeId) continue;
    if (!candidate.info.isLoginTab) {
      return candidateId;
    }
    if (evictId === null) {
      evictId = candidateId;
    }
  }
  return evictId;
}

export function attachTabEventListeners(params: {
  id: string;
  record: TabRecord;
  tabSession: Session;
  emitEvent: (event: DesktopEvent) => void;
  onScheduleLoginCheck: (tabId: string, tabSession: Session) => void;
  onShowContextMenu: (record: TabRecord, menuParams: ContextMenuParams) => void;
  onEjectExternalUrl: (url: string, accountKey: string, tabId?: string) => void;
  onOpenTab: (req: OpenWebTabRequest) => WebTabInfo;
}): void {
  const {
    id,
    record,
    tabSession,
    emitEvent,
    onScheduleLoginCheck,
    onShowContextMenu,
    onEjectExternalUrl,
    onOpenTab,
  } = params;
  const wc = record.view.webContents;

  const syncNavState = () => {
    if (wc.isDestroyed()) return;
    record.info.url = wc.getURL() || record.info.url;
    record.info.title = wc.getTitle() || record.info.title;
    record.info.canGoBack = wc.navigationHistory.canGoBack();
    record.info.canGoForward = wc.navigationHistory.canGoForward();
    emitEvent({ type: 'tab-updated', tab: { ...record.info } });
  };

  const onStartLoading = () => {
    record.info.isLoading = true;
    syncNavState();
  };
  const onStopLoading = () => {
    record.info.isLoading = false;
    syncNavState();
  };
  const onTitleUpdated = (_event: Electron.Event, title: string) => {
    record.info.title = title;
    syncNavState();
  };
  const onNavigate = (_event: Electron.Event, url: string) => {
    record.info.url = url;
    syncNavState();
    if (record.info.isLoginTab && isBaiduDomain(url)) {
      onScheduleLoginCheck(id, tabSession);
    }
  };
  const onFinishLoad = () => {
    record.info.isLoading = false;
    syncNavState();
    if (record.info.isLoginTab && isBaiduDomain(record.info.url)) {
      onScheduleLoginCheck(id, tabSession);
    }
  };
  const onContextMenu = (_event: Electron.Event, menuParams: ContextMenuParams) => {
    onShowContextMenu(record, menuParams);
  };
  const guardEmbeddedNavigation = (event: Electron.Event, url: string) => {
    if (isAllowedEmbeddedBaiduHost(url)) {
      return;
    }
    event.preventDefault();
    if (isSafeHttpUrl(url)) {
      onEjectExternalUrl(url, record.info.accountKey, id);
    }
  };
  const onCertificateError = (
    event: Electron.Event,
    _url: string,
    _error: string,
    _certificate: Electron.Certificate,
    callback: (isTrusted: boolean) => void,
  ) => {
    event.preventDefault();
    callback(false);
  };
  const onWillFrameNavigate = (
    details: Electron.Event<Electron.WebContentsWillFrameNavigateEventParams>,
  ) => {
    const targetUrl = details.url;
    if (targetUrl === 'about:blank' || isAllowedEmbeddedBaiduHost(targetUrl)) {
      return;
    }
    if (!details.isMainFrame && isAllowedEmbeddedSubframeUrl(targetUrl)) {
      return;
    }
    details.preventDefault();
    if (details.isMainFrame && isSafeHttpUrl(targetUrl)) {
      onEjectExternalUrl(targetUrl, record.info.accountKey, id);
    }
  };

  const onWillAttachWebview = (event: Electron.Event) => {
    event.preventDefault();
  };

  wc.on('will-navigate', guardEmbeddedNavigation);
  wc.on('will-redirect', guardEmbeddedNavigation);
  wc.on('will-frame-navigate', onWillFrameNavigate);
  wc.on('will-attach-webview', onWillAttachWebview);
  wc.on('certificate-error', onCertificateError);
  wc.on('did-start-loading', onStartLoading);
  wc.on('did-stop-loading', onStopLoading);
  wc.on('page-title-updated', onTitleUpdated);
  wc.on('did-navigate', onNavigate);
  wc.on('did-navigate-in-page', onNavigate);
  wc.on('did-finish-load', onFinishLoad);
  wc.on('context-menu', onContextMenu);

  record.cleanupFns.push(() => {
    if (!wc.isDestroyed()) {
      wc.removeListener('will-navigate', guardEmbeddedNavigation);
      wc.removeListener('will-redirect', guardEmbeddedNavigation);
      wc.removeListener('will-frame-navigate', onWillFrameNavigate);
      wc.removeListener('will-attach-webview', onWillAttachWebview);
      wc.removeListener('certificate-error', onCertificateError);
      wc.removeListener('did-start-loading', onStartLoading);
      wc.removeListener('did-stop-loading', onStopLoading);
      wc.removeListener('page-title-updated', onTitleUpdated);
      wc.removeListener('did-navigate', onNavigate);
      wc.removeListener('did-navigate-in-page', onNavigate);
      wc.removeListener('did-finish-load', onFinishLoad);
      wc.removeListener('context-menu', onContextMenu);
    }
  });

  // Keep allowlisted Baidu/Tieba popups inside this account space; eject all external links.
  wc.setWindowOpenHandler(({ url }) => {
    if (!isAllowedEmbeddedBaiduHost(url)) {
      if (isSafeHttpUrl(url)) {
        onEjectExternalUrl(url, record.info.accountKey, id);
      }
      return { action: 'deny' };
    }
    onOpenTab({
      url,
      accountKey: record.info.accountKey,
      role: record.info.role,
      activate: true,
    });
    return { action: 'deny' };
  });
}

export function showTabContextMenu(params: {
  menuApi: typeof ElectronMenu;
  clipboardApi: Clipboard;
  mainWindow: BrowserWindow;
  record: TabRecord;
  menuParams: ContextMenuParams;
  knownAccounts: Map<string, { accountKey: string; label: string }>;
  emitEvent: (event: DesktopEvent) => void;
  onEjectExternalUrl: (url: string, accountKey: string, tabId?: string) => void;
  onOpenTab: (req: OpenWebTabRequest) => WebTabInfo;
  onOpenLoginTab: (role?: AccountRole, label?: string) => WebTabInfo;
}): void {
  const {
    menuApi,
    clipboardApi,
    mainWindow,
    record,
    menuParams,
    knownAccounts,
    emitEvent,
    onEjectExternalUrl,
    onOpenTab,
    onOpenLoginTab,
  } = params;

  const targetUrl = menuParams.linkURL || menuParams.pageURL || record.info.url;
  const pageUrl = menuParams.pageURL || record.info.url;
  const parsed = parseTiebaLink(targetUrl);
  const pageParsed = parseTiebaLink(pageUrl);
  const effectiveParsed = parsed.kind !== 'other' ? parsed : pageParsed;

  const emitAction = (action: ContextMenuAction, targetAccountKey?: string) => {
    const payload: ContextMenuPayload = {
      tabId: record.info.id,
      url: targetUrl,
      pageUrl,
      parsed: effectiveParsed,
      selectionText: menuParams.selectionText?.trim() || undefined,
      targetAccountKey,
    };
    emitEvent({ type: 'context-action', action, payload });
  };

  const accountSubmenu: MenuItemConstructorOptions[] = [];
  for (const acc of knownAccounts.values()) {
    accountSubmenu.push({
      label: acc.accountKey === record.info.accountKey ? `${acc.label}（当前）` : acc.label,
      click: () => {
        if (!isSafeHttpUrl(targetUrl)) {
          return;
        }
        if (!isAllowedEmbeddedBaiduHost(targetUrl)) {
          onEjectExternalUrl(targetUrl, acc.accountKey, record.info.id);
          return;
        }
        onOpenTab({
          url: targetUrl,
          accountKey: acc.accountKey,
          label: acc.label,
          activate: true,
        });
      },
    });
  }
  if (accountSubmenu.length > 0) {
    accountSubmenu.push({ type: 'separator' });
  }
  accountSubmenu.push({
    label: '登录新账号并打开…',
    click: () => {
      onOpenLoginTab(record.info.role ?? 'reader');
    },
  });

  const template: MenuItemConstructorOptions[] = [];

  if (effectiveParsed.kind === 'user' || effectiveParsed.kind === 'thread') {
    template.push({
      label: '打开个人档案 / 封禁',
      click: () => emitAction('open_user_profile'),
    });
  }

  if (effectiveParsed.kind === 'thread') {
    template.push({
      label: '以简洁模式阅读此帖',
      click: () => emitAction('open_thread_reader'),
    });
  }

  template.push(
    {
      label: '截取长图取证',
      click: () => emitAction('capture_screenshot'),
    },
    {
      label: '送去规则试跑',
      click: () => emitAction('send_to_rule_test'),
    },
    {
      label: '换账号打开',
      submenu: accountSubmenu,
    },
  );

  if (menuParams.linkURL && isSafeHttpUrl(menuParams.linkURL)) {
    const isAllowedInternal = isAllowedEmbeddedBaiduHost(menuParams.linkURL);
    template.push(
      { type: 'separator' },
      isAllowedInternal
        ? {
            label: '在新标签页打开链接',
            click: () => {
              onOpenTab({
                url: menuParams.linkURL,
                accountKey: record.info.accountKey,
                role: record.info.role,
                activate: true,
              });
            },
          }
        : {
            label: '在系统浏览器打开链接',
            click: () => {
              onEjectExternalUrl(menuParams.linkURL, record.info.accountKey, record.info.id);
            },
          },
      {
        label: '复制链接地址',
        click: () => clipboardApi.writeText(menuParams.linkURL),
      },
    );
  }

  if (menuParams.selectionText) {
    template.push(
      { type: 'separator' },
      {
        label: '复制选中文字',
        role: 'copy',
      },
    );
  } else if (menuParams.isEditable) {
    template.push(
      { type: 'separator' },
      { label: '复制', role: 'copy' },
      { label: '粘贴', role: 'paste' },
      { label: '全选', role: 'selectAll' },
    );
  }

  const menu = menuApi.buildFromTemplate(template);
  menu.popup({ window: mainWindow });
}
