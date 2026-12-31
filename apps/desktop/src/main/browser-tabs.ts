import crypto from 'node:crypto';
import path from 'node:path';
import {
  Menu,
  WebContentsView,
  app,
  clipboard,
  session,
  shell,
  type BrowserWindow,
  type Session,
  type WebContents,
} from 'electron';
import {
  TIEBA_LOGIN_URL,
  isAllowedEmbeddedBaiduHost,
  isSafeHttpUrl,
  unwrapExternalUrl,
} from '../shared/tieba-url';
import type {
  AccountRole,
  DesktopEvent,
  NavigateWebTabAction,
  OpenWebTabRequest,
  WebTabInfo,
} from '../shared/types';
import type { CoreProcessManager } from './core-process';
import type { ViewportCoordinator } from './viewport-coordinator';
import {
  attachLoginCookieWatcher,
  preInjectTabCookies,
  resolveBaiduAuthCookies,
  trySyncLoginAccount,
} from './browser-tabs/cookie-sync';
import {
  appendLoginTrace as appendLoginTraceImpl,
  buildLoginTraceLine,
  clearAccountSpaceAliases,
  findAccountIdForKeyAlias,
  hardenTabSession,
  isTiebaHostUrl,
  linkAccountSpaceAlias,
  loadAccountSpaces,
  partitionForAccount,
  queueExternalUrlConfirmation,
  resolveAccountKeyAlias,
  sanitizeDesktopUserAgent,
} from './browser-tabs/session-utils';
import {
  attachTabEventListeners,
  createViewAdapter,
  selectTabIdToEvict,
  showTabContextMenu,
} from './browser-tabs/tab-layout';
import {
  DEFAULT_ROLE,
  MAX_CONCURRENT_TABS,
  MISSING_ACCOUNT_KEY_ERROR,
  type BrowserTabManagerOptions,
  type ElectronViewBinder,
  type FetchDesktopAccountCookiesFn,
  type LoginTracePayload,
  type LoginWatcherState,
  type PersistedAccountSpaces,
  type TabRecord,
} from './browser-tabs/types';

export type {
  BrowserTabManagerOptions,
  ElectronViewBinder,
  FetchDesktopAccountCookiesFn,
  LoginTracePayload,
};
export {
  MAX_CONCURRENT_TABS,
  buildLoginTraceLine,
  isTiebaHostUrl,
  partitionForAccount,
  resolveBaiduAuthCookies,
  sanitizeDesktopUserAgent,
};

export function appendLoginTrace(payload: LoginTracePayload, isPackaged?: boolean): void {
  const packaged = isPackaged ?? app?.isPackaged !== false;
  appendLoginTraceImpl(payload, packaged);
}

export class BrowserTabManager {
  private readonly mainWindow: BrowserWindow;
  private readonly coordinator: ViewportCoordinator;
  private readonly viewBinder: ElectronViewBinder;
  private readonly coreProcess: CoreProcessManager;
  private readonly fetchAccountCookies?: FetchDesktopAccountCookiesFn;
  private readonly emitEvent: (event: DesktopEvent) => void;
  private readonly openExternalFn: (url: string) => Promise<void> | void;
  private readonly accountSpacesFile: string | null;
  private readonly accountSpaces: PersistedAccountSpaces;
  private readonly isPackaged: boolean | undefined;
  private readonly maxTabs: number;

  private readonly tabs = new Map<string, TabRecord>();
  private readonly loginStates = new Map<string, LoginWatcherState>();
  private readonly knownAccounts = new Map<string, { accountKey: string; label: string }>();
  private readonly hardenedPartitions = new Set<string>();
  private readonly injectingPartitions = new Map<string, number>();
  private readonly pendingExternalUrls = new Map<
    string,
    { url: string; host: string; expiresAt: number; accountKey: string }
  >();

  constructor(options: BrowserTabManagerOptions) {
    this.mainWindow = options.mainWindow;
    this.coordinator = options.coordinator;
    this.viewBinder = options.viewBinder;
    this.coreProcess = options.coreProcess;
    this.fetchAccountCookies = options.fetchAccountCookies;
    this.emitEvent = options.emitEvent;
    this.openExternalFn = options.openExternalUrl ?? ((url: string) => shell.openExternal(url));
    this.accountSpacesFile = options.userDataDir
      ? path.join(options.userDataDir, 'account-spaces.json')
      : null;
    this.accountSpaces = loadAccountSpaces(this.accountSpacesFile);
    this.isPackaged = options.isPackaged;
    this.maxTabs =
      typeof options.maxTabs === 'number' && Number.isFinite(options.maxTabs) && options.maxTabs >= 1
        ? Math.floor(options.maxTabs)
        : MAX_CONCURRENT_TABS;
    for (const [accountKey, label] of Object.entries(this.accountSpaces.labels)) {
      this.knownAccounts.set(accountKey, { accountKey, label });
    }
  }

  getWebContents(tabId: string): WebContents | null {
    const record = this.tabs.get(tabId);
    if (!record || record.view.webContents.isDestroyed()) return null;
    return record.view.webContents;
  }

  isLoginTab(tabId: string): boolean {
    return Boolean(this.tabs.get(tabId)?.info.isLoginTab);
  }

  listTabs(): WebTabInfo[] {
    return Array.from(this.tabs.values()).map((r) => ({ ...r.info }));
  }

  openTab(req: OpenWebTabRequest): WebTabInfo {
    if (!isSafeHttpUrl(req.url)) {
      throw new Error('仅支持打开 http/https 网页链接');
    }
    if (!isAllowedEmbeddedBaiduHost(req.url)) {
      throw new Error('内嵌网页仅允许打开百度贴吧安全站点，外部链接请在系统浏览器打开');
    }
    if (!req.isLoginTab) {
      const rawAccountKey = typeof req.accountKey === 'string' ? req.accountKey.trim() : '';
      if (!rawAccountKey || rawAccountKey.toLowerCase() === 'default') {
        throw new Error(MISSING_ACCOUNT_KEY_ERROR);
      }
    } else if (req.accountKey !== undefined && req.accountKey.trim() === '') {
      throw new Error('指定的账号空间不能为空');
    }

    const id = req.tabId?.trim() || `tab-${crypto.randomUUID()}`;
    const isLoginTab = Boolean(req.isLoginTab);
    const requestedAccountKey =
      req.accountKey !== undefined
        ? resolveAccountKeyAlias(this.accountSpaces, req.accountKey, isLoginTab)
        : undefined;
    const existing = this.tabs.get(id);
    if (existing) {
      const sameAccount =
        requestedAccountKey !== undefined
          ? existing.info.accountKey === requestedAccountKey
          : isLoginTab && existing.info.isLoginTab;
      if (!sameAccount || existing.info.isLoginTab !== isLoginTab) {
        this.closeTab(id);
      } else {
        if (existing.info.url !== req.url) {
          const existingPartition = partitionForAccount(existing.info.accountKey);
          const accountIdCandidate = findAccountIdForKeyAlias(
            this.accountSpaces,
            existing.info.accountKey,
            req.accountKey,
          );
          void this.preInjectAndLoad(
            id,
            session.fromPartition(existingPartition),
            existingPartition,
            accountIdCandidate,
            req.url,
            existing.view.webContents,
            existing.info.isLoginTab,
          );
        }
        if (req.activate !== false) this.coordinator.setActiveTab(id);
        return { ...existing.info };
      }
    }

    if (this.tabs.size >= this.maxTabs) {
      const activeId =
        typeof this.coordinator.getState === 'function'
          ? this.coordinator.getState().activeWebTabId
          : null;
      const evictId = selectTabIdToEvict(this.tabs, activeId);
      if (!evictId) {
        throw new Error(`内嵌标签页已达上限（最多 ${this.maxTabs} 个），请先关闭部分标签页`);
      }
      this.closeTab(evictId);
    }

    const accountKey =
      requestedAccountKey ??
      resolveAccountKeyAlias(this.accountSpaces, req.accountKey, isLoginTab);
    const partitionName = partitionForAccount(accountKey);
    const tabSession = session.fromPartition(partitionName);
    hardenTabSession(partitionName, tabSession, this.hardenedPartitions);
    this.registerKnownAccount(accountKey, req.label);

    const view = new WebContentsView({
      webPreferences: {
        session: tabSession,
        contextIsolation: true,
        nodeIntegration: false,
        nodeIntegrationInSubFrames: false,
        nodeIntegrationInWorker: false,
        sandbox: true,
        webSecurity: true,
        allowRunningInsecureContent: false,
        webviewTag: false,
        navigateOnDragDrop: false,
        safeDialogs: true,
        spellcheck: false,
      },
    });
    const wc = view.webContents;
    const cleanUa = sanitizeDesktopUserAgent(wc.getUserAgent());
    if (cleanUa) {
      wc.setUserAgent(cleanUa);
      tabSession.setUserAgent(cleanUa);
    }
    const info: WebTabInfo = {
      id,
      accountKey,
      label: req.label,
      role: req.role ?? DEFAULT_ROLE,
      url: req.url,
      title: isLoginTab ? '登录百度账号' : '加载中…',
      isLoading: true,
      canGoBack: false,
      canGoForward: false,
      isLoginTab,
    };

    const cleanupFns: Array<() => void> = [];
    const record: TabRecord = { info, view, cleanupFns };
    this.tabs.set(id, record);

    attachTabEventListeners({
      id,
      record,
      tabSession,
      emitEvent: this.emitEvent,
      onScheduleLoginCheck: (tabId, ses) => this.scheduleLoginCookieCheck(tabId, ses),
      onShowContextMenu: (rec, menuParams) => {
        showTabContextMenu({
          menuApi: Menu,
          clipboardApi: clipboard,
          mainWindow: this.mainWindow,
          record: rec,
          menuParams,
          knownAccounts: this.knownAccounts,
          emitEvent: this.emitEvent,
          onEjectExternalUrl: (url, key, tId) => this.requestExternalUrlConfirmation(url, key, tId),
          onOpenTab: (openReq) => this.openTab(openReq),
          onOpenLoginTab: (role, label) => this.openLoginTab(role, label),
        });
      },
      onEjectExternalUrl: (url, key, tId) => this.requestExternalUrlConfirmation(url, key, tId),
      onOpenTab: (openReq) => this.openTab(openReq),
    });

    if (record.info.isLoginTab) {
      attachLoginCookieWatcher({
        tabId: id,
        partitionName,
        tabSession,
        cleanupFns,
        loginStates: this.loginStates,
        injectingPartitions: this.injectingPartitions,
        onScheduleCheck: (tabId, ses) => this.scheduleLoginCookieCheck(tabId, ses),
      });
    }

    this.viewBinder.bind(id, view);
    this.coordinator.registerView(createViewAdapter(id, view));
    if (req.activate !== false) this.coordinator.setActiveTab(id);

    const accountIdCandidate = findAccountIdForKeyAlias(
      this.accountSpaces,
      accountKey,
      req.accountKey,
    );
    void this.preInjectAndLoad(
      id,
      tabSession,
      partitionName,
      accountIdCandidate,
      req.url,
      wc,
      isLoginTab,
    );

    this.emitEvent({ type: 'tab-updated', tab: { ...record.info } });
    return { ...record.info };
  }

  openLoginTab(role: AccountRole = 'moderator', label?: string): WebTabInfo {
    const accountKey = `login_${Date.now()}_${crypto.randomBytes(3).toString('hex')}`;
    return this.openTab({
      url: TIEBA_LOGIN_URL,
      accountKey,
      label: label?.trim() || '网页登录账号',
      role,
      activate: true,
      isLoginTab: true,
    });
  }

  switchTab(tabId: string | null): { activeWebTabId: string | null } {
    const state = this.coordinator.setActiveTab(tabId);
    return { activeWebTabId: state.activeWebTabId };
  }

  closeTab(tabId: string): { closed: boolean } {
    const record = this.tabs.get(tabId);
    if (!record) return { closed: false };
    const loginState = this.loginStates.get(tabId);
    if (loginState?.debounceTimer) clearTimeout(loginState.debounceTimer);
    this.loginStates.delete(tabId);
    for (const cleanup of record.cleanupFns.splice(0)) cleanup();
    this.tabs.delete(tabId);
    this.coordinator.unregisterView(tabId);
    this.viewBinder.unbind(tabId);
    this.emitEvent({ type: 'tab-closed', tabId });
    return { closed: true };
  }

  navigateTab(tabId: string, action: NavigateWebTabAction): { ok: boolean } {
    const record = this.tabs.get(tabId);
    const wc = this.getWebContents(tabId);
    if (!record || !wc) return { ok: false };

    const targetUrl = typeof action === 'string' ? action : action.type === 'url' ? action.url : null;
    if (targetUrl !== null) {
      if (!isSafeHttpUrl(targetUrl)) throw new Error('仅支持跳转 http/https 网页链接');
      if (!isAllowedEmbeddedBaiduHost(targetUrl)) {
        this.requestExternalUrlConfirmation(targetUrl, record.info.accountKey, tabId);
        return { ok: false };
      }
      void wc.loadURL(targetUrl).catch(() => {
        console.warn(`[tabs] navigation failed for tab ${tabId}`);
      });
      return { ok: true };
    }
    if (typeof action === 'string') return { ok: false };
    switch (action.type) {
      case 'back':
        if (wc.navigationHistory.canGoBack()) wc.navigationHistory.goBack();
        return { ok: true };
      case 'forward':
        if (wc.navigationHistory.canGoForward()) wc.navigationHistory.goForward();
        return { ok: true };
      case 'reload':
        wc.reload();
        return { ok: true };
      case 'stop':
        wc.stop();
        return { ok: true };
      default:
        return { ok: false };
    }
  }

  async confirmExternalUrl(token: string): Promise<{ ok: boolean; error?: string }> {
    const trimmed = typeof token === 'string' ? token.trim() : '';
    if (!trimmed) return { ok: false, error: '链接确认已过期，请重新点击' };
    const entry = this.pendingExternalUrls.get(trimmed);
    // One-time token: delete BEFORE opening so replays always fail.
    this.pendingExternalUrls.delete(trimmed);
    if (!entry || entry.expiresAt <= Date.now()) {
      return { ok: false, error: '链接确认已过期，请重新点击' };
    }
    const unwrapped = unwrapExternalUrl(entry.url);
    if (!unwrapped) return { ok: false, error: '仅支持打开安全的 http/https 外部链接' };
    await Promise.resolve(this.openExternalFn(unwrapped.targetUrl));
    return { ok: true };
  }

  async clearAccountSession(accountKey: string): Promise<{ ok: boolean }> {
    const raw = typeof accountKey === 'string' ? accountKey.trim() : '';
    if (!raw) throw new Error('指定的账号空间不能为空');
    const resolvedKey = resolveAccountKeyAlias(this.accountSpaces, raw, true);
    for (const record of Array.from(this.tabs.values())) {
      if (record.info.accountKey === resolvedKey) this.closeTab(record.info.id);
    }
    const ses = session.fromPartition(partitionForAccount(resolvedKey));
    for (const [token, entry] of Array.from(this.pendingExternalUrls.entries())) {
      if (entry.accountKey === resolvedKey || entry.accountKey === raw) {
        this.pendingExternalUrls.delete(token);
      }
    }
    const clearOps: Array<Promise<unknown>> = [ses.clearStorageData(), ses.clearCache()];
    if (typeof ses.clearAuthCache === 'function') {
      clearOps.push(ses.clearAuthCache());
    }
    await Promise.all(clearOps);
    clearAccountSpaceAliases(
      this.accountSpacesFile,
      this.accountSpaces,
      this.knownAccounts,
      resolvedKey,
      raw,
    );
    return { ok: true };
  }

  disposeAll(): void {
    for (const id of Array.from(this.tabs.keys())) this.closeTab(id);
    this.pendingExternalUrls.clear();
    this.injectingPartitions.clear();
  }

  public requestExternalUrlConfirmation(
    url: string,
    accountKey = 'main-window',
    tabId?: string,
  ): void {
    queueExternalUrlConfirmation({
      pendingExternalUrls: this.pendingExternalUrls,
      emitEvent: this.emitEvent,
      url,
      accountKey,
      tabId,
    });
  }

  private async preInjectAndLoad(
    id: string,
    tabSession: Session,
    partitionName: string,
    accountId: string,
    url: string,
    wc: WebContents,
    isLoginTab: boolean,
  ): Promise<void> {
    if (!isLoginTab && this.fetchAccountCookies) {
      await preInjectTabCookies({
        tabSession,
        partitionName,
        accountId,
        fetchAccountCookies: this.fetchAccountCookies,
        injectingPartitions: this.injectingPartitions,
      });
    }
    if (!wc.isDestroyed()) {
      await wc.loadURL(url).catch((error) => {
        const msg = error instanceof Error ? error.message : String(error);
        console.warn(`[tabs] loadURL failed for ${id}: ${msg}`);
      });
    }
  }

  private registerKnownAccount(accountKey: string, label?: string): void {
    const existing = this.knownAccounts.get(accountKey);
    const display =
      label?.trim() || existing?.label || (accountKey === 'default' ? '默认空间' : accountKey);
    this.knownAccounts.set(accountKey, { accountKey, label: display });
  }

  private scheduleLoginCookieCheck(tabId: string, tabSession: Session): void {
    const state = this.loginStates.get(tabId);
    if (!state) return;
    if (state.debounceTimer) clearTimeout(state.debounceTimer);
    state.debounceTimer = setTimeout(() => {
      state.debounceTimer = null;
      const packaged = this.isPackaged ?? app?.isPackaged !== false;
      void trySyncLoginAccount({
        tabId,
        tabSession,
        tabs: this.tabs,
        loginStates: this.loginStates,
        coreProcess: this.coreProcess,
        isPackaged: packaged,
        emitEvent: this.emitEvent,
        registerKnownAccount: (key, label) => this.registerKnownAccount(key, label),
        linkAccountSpace: (key, acc, label) =>
          linkAccountSpaceAlias(this.accountSpacesFile, this.accountSpaces, key, acc, label),
      });
    }, 600);
  }
}
