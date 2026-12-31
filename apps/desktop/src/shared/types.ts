export type AccountRole = 'moderator' | 'crawler' | 'reader';

export type ServerConnectionMode = 'desktop_local' | 'dev_external';

export interface ServerConnectionInfo {
  baseUrl: string;
  wsUrl: string;
  token: string | null;
  mode: ServerConnectionMode;
  version?: string;
  managed: boolean;
}

export interface ContentRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface ViewportLayoutInput {
  activeWebTabId: string | null;
  contentRect: ContentRect;
  rightDrawerWidth: number;
}

export interface ViewportComputedState {
  activeWebTabId: string | null;
  contentRect: ContentRect;
  effectiveRect: ContentRect;
  rightDrawerWidth: number;
  modalCount: number;
  isViewVisible: boolean;
  snapshotDataUrl: string | null;
}

export interface WebTabInfo {
  id: string;
  accountKey: string;
  label?: string;
  role?: AccountRole;
  url: string;
  title: string;
  isLoading: boolean;
  canGoBack: boolean;
  canGoForward: boolean;
  isLoginTab: boolean;
}

export interface OpenWebTabRequest {
  tabId?: string;
  url: string;
  accountKey?: string;
  label?: string;
  role?: AccountRole;
  activate?: boolean;
  isLoginTab?: boolean;
}

export type NavigateWebTabAction =
  | string
  | { type: 'url'; url: string }
  | { type: 'back' }
  | { type: 'forward' }
  | { type: 'reload' }
  | { type: 'stop' };

export interface TabScreenshotOptions {
  fullPage?: boolean;
}

export interface TabScreenshotResult {
  dataUrl: string;
  width: number;
  height: number;
  fullPage: boolean;
  url: string;
  title: string;
}

export interface TabReadOnlySummary {
  url: string;
  title: string;
  textExcerpt: string;
  truncated: boolean;
}

export interface NativeNotificationRequest {
  title: string;
  body: string;
  deepLink?: Record<string, unknown> | null;
  sound?: boolean;
}

export type ParsedTiebaLinkKind = 'user' | 'thread' | 'forum' | 'other';

export interface ParsedTiebaLink {
  kind: ParsedTiebaLinkKind;
  url: string;
  tid?: number;
  pid?: number;
  fid?: number;
  fname?: string;
  userName?: string;
  portrait?: string;
}

export type ContextMenuAction =
  | 'open_user_profile'
  | 'open_thread_reader'
  | 'capture_screenshot'
  | 'send_to_rule_test'
  | 'reopen_with_account';

export interface ContextMenuPayload {
  tabId: string;
  url: string;
  pageUrl: string;
  parsed: ParsedTiebaLink;
  selectionText?: string;
  targetAccountKey?: string;
}

export type CoreLifecycleStatus =
  | 'starting'
  | 'ready'
  | 'restarting'
  | 'error'
  | 'stopped';

export type CoreFailureCategory =
  | 'missing_or_quarantined'
  | 'permission_denied'
  | 'startup_timeout'
  | 'unexpected_exit';

export interface CoreFailureInfo {
  category: CoreFailureCategory;
  title: string;
  description: string;
}

export interface TraySignSummary {
  loggedIn: boolean;
  signed: number;
  total: number;
  lastCheckedAt?: string;
}

export interface DiagnosticExportResult {
  ok: boolean;
  canceled?: boolean;
  filePath?: string;
  sizeBytes?: number;
  message: string;
}

export interface DesktopActionResult {
  ok: boolean;
  error?: string;
}

export type UpdateProgressPhase =
  | 'downloading'
  | 'verifying'
  | 'launching'
  | 'done'
  | 'error';

export interface UpdateDownloadRequest {
  downloadUrl: string;
  fileName: string;
  checksumsUrl?: string | null;
  expectedAssetName?: string | null;
  mirrorPrefix?: string | null;
}

export interface UpdateDownloadResult {
  ok: boolean;
  filePath?: string;
  verified?: boolean;
  error?: string;
}

export type DesktopEvent =
  | { type: 'tab-updated'; tab: WebTabInfo }
  | { type: 'tab-closed'; tabId: string }
  | { type: 'active-tab-changed'; tabId: string | null }
  | {
      type: 'modal-snapshot';
      tabId: string | null;
      dataUrl: string | null;
      modalCount: number;
    }
  | {
      type: 'account-synced';
      account: Record<string, unknown>;
      role: AccountRole;
      tabId: string;
    }
  | { type: 'account-sync-error'; message: string; tabId: string }
  | {
      type: 'context-action';
      action: ContextMenuAction;
      payload: ContextMenuPayload;
    }
  | { type: 'notification-click'; deepLink: Record<string, unknown> | null }
  | { type: 'patrol-paused-changed'; paused: boolean }
  | {
      type: 'core-status';
      status: CoreLifecycleStatus;
      message?: string;
      failure?: CoreFailureInfo;
      connection?: ServerConnectionInfo;
    }
  | {
      type: 'wake-from-sleep';
      timestamp: number;
    }
  | {
      type: 'external-url-request';
      token: string;
      url: string;
      host: string;
      tabId?: string;
      accountKey?: string;
    }
  | {
      type: 'update-progress';
      phase: UpdateProgressPhase;
      downloaded: number;
      total: number;
      percent: number;
      message?: string;
    };

export interface DesktopPreferences {
  autoStart: boolean;
  startMinimizedToTray: boolean;
  closeToTray: boolean;
  scheduledWakeupEnabled: boolean;
  scheduledWakeupIntervalMinutes: number;
}

export type ScheduledWakeupMechanism =
  | 'systemd-user'
  | 'schtasks'
  | 'launchd'
  | 'unsupported';

export interface ScheduledWakeupStatus {
  ok?: boolean;
  active?: boolean;
  supported: boolean;
  platform: string;
  enabled: boolean;
  intervalMinutes: number;
  mechanism: ScheduledWakeupMechanism;
  taskName: string;
  dryRun?: boolean;
  message?: string;
}

export const IPC_CHANNELS = {
  getServerConnection: 'tieba:core:get-connection',
  openWebTab: 'tieba:tabs:open',
  switchWebTab: 'tieba:tabs:switch',
  closeWebTab: 'tieba:tabs:close',
  navigateWebTab: 'tieba:tabs:navigate',
  updateViewportLayout: 'tieba:viewport:update-layout',
  setModalOverlayActive: 'tieba:viewport:set-modal-active',
  openAccountLoginWindow: 'tieba:accounts:open-login',
  captureTabScreenshot: 'tieba:tabs:capture-screenshot',
  getTabReadOnlySummary: 'tieba:tabs:read-only-summary',
  showNativeNotification: 'tieba:notify:show',
  setPatrolPaused: 'tieba:tray:set-patrol-paused',
  getDesktopPrefs: 'tieba:prefs:get',
  setDesktopPrefs: 'tieba:prefs:set',
  updateDesktopPrefs: 'tieba:prefs:update',
  getScheduledWakeupStatus: 'tieba:scheduler:get-status',
  configureScheduledWakeup: 'tieba:scheduler:configure',
  exportDiagnostics: 'tieba:diagnostics:export',
  openInstallDir: 'tieba:app:open-install-dir',
  openAvFaq: 'tieba:app:open-av-faq',
  retryCoreStart: 'tieba:core:retry-start',
  updateTraySignSummary: 'tieba:tray:update-sign-summary',
  confirmExternalUrl: 'desktop:confirm-external-url',
  clearAccountSession: 'desktop:clear-account-session',
  openUpdateRelease: 'tieba:update:open-release',
  downloadAndInstallUpdate: 'tieba:update:download-install',
  desktopEvent: 'tieba:desktop:event',
} as const;

export interface TiebaDesktopAPI {
  readonly isDesktop: true;
  readonly platform: string;
  getServerConnection(): Promise<ServerConnectionInfo>;
  openWebTab(req: OpenWebTabRequest): Promise<WebTabInfo>;
  switchWebTab(tabId: string | null): Promise<{ activeWebTabId: string | null }>;
  closeWebTab(tabId: string): Promise<{ closed: boolean }>;
  navigateWebTab(
    tabId: string,
    action: NavigateWebTabAction,
  ): Promise<{ ok: boolean }>;
  updateViewportLayout(
    layout: Partial<ViewportLayoutInput>,
  ): Promise<ViewportComputedState>;
  setModalOverlayActive(
    active: boolean,
    sourceId?: string,
  ): Promise<ViewportComputedState>;
  openAccountLoginWindow(
    role?: AccountRole,
    label?: string,
  ): Promise<WebTabInfo>;
  captureTabScreenshot(
    tabId: string,
    options?: TabScreenshotOptions,
  ): Promise<TabScreenshotResult>;
  getTabReadOnlySummary(
    tabId: string,
    maxChars?: number,
  ): Promise<TabReadOnlySummary>;
  showNativeNotification(
    req: NativeNotificationRequest,
  ): Promise<{ shown: boolean }>;
  setPatrolPaused(paused: boolean): Promise<{ paused: boolean }>;
  getDesktopPrefs(): Promise<DesktopPreferences>;
  setDesktopPrefs(patch: Partial<DesktopPreferences>): Promise<DesktopPreferences>;
  updateDesktopPrefs(patch: Partial<DesktopPreferences>): Promise<DesktopPreferences>;
  getScheduledWakeupStatus(): Promise<ScheduledWakeupStatus>;
  configureScheduledWakeup(
    enabled: boolean,
    intervalMinutes?: number,
  ): Promise<ScheduledWakeupStatus>;
  exportDiagnostics(): Promise<DiagnosticExportResult>;
  openInstallDir(): Promise<DesktopActionResult>;
  openAvFaq(): Promise<DesktopActionResult>;
  retryCoreStart(): Promise<DesktopActionResult>;
  updateTraySignSummary(summary: TraySignSummary | null): Promise<{ ok: boolean }>;
  onWakeFromSleep(listener: () => void): () => void;
  confirmExternalUrl(token: string): Promise<{ ok: boolean; error?: string }>;
  clearAccountSession(accountKey: string): Promise<{ ok: boolean }>;
  openUpdateRelease(url: string): Promise<void>;
  downloadAndInstallUpdate(
    opts: UpdateDownloadRequest,
  ): Promise<UpdateDownloadResult>;
  setZoomFactor(factor: number): number;
  onDesktopEvent(listener: (event: DesktopEvent) => void): () => void;
}
