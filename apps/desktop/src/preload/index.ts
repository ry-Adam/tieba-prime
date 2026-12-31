import { contextBridge, ipcRenderer, webFrame, type IpcRendererEvent } from 'electron';
import type {
  AccountRole,
  DesktopEvent,
  DesktopPreferences,
  IPC_CHANNELS as SharedIpcChannels,
  NativeNotificationRequest,
  NavigateWebTabAction,
  OpenWebTabRequest,
  TabScreenshotOptions,
  TiebaDesktopAPI,
  TraySignSummary,
  UpdateDownloadRequest,
  ViewportLayoutInput,
} from '../shared/types';

// Inlined so sandboxed preload never emits runtime relative imports.
const DESKTOP_IPC_CHANNELS = {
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

// Compile-time check ensuring inlined channels stay strictly aligned with shared/types.ts.
type _AssertTrue<T extends true> = T;
type _ChannelsAligned = _AssertTrue<
  typeof DESKTOP_IPC_CHANNELS extends typeof SharedIpcChannels
    ? typeof SharedIpcChannels extends typeof DESKTOP_IPC_CHANNELS
      ? true
      : never
    : never
>;
export type { _ChannelsAligned };

const desktopApi: TiebaDesktopAPI = {
  isDesktop: true,
  platform: process.platform,

  getServerConnection() {
    return ipcRenderer.invoke(DESKTOP_IPC_CHANNELS.getServerConnection);
  },

  openWebTab(req: OpenWebTabRequest) {
    return ipcRenderer.invoke(DESKTOP_IPC_CHANNELS.openWebTab, req);
  },

  switchWebTab(tabId: string | null) {
    return ipcRenderer.invoke(DESKTOP_IPC_CHANNELS.switchWebTab, tabId);
  },

  closeWebTab(tabId: string) {
    return ipcRenderer.invoke(DESKTOP_IPC_CHANNELS.closeWebTab, tabId);
  },

  navigateWebTab(tabId: string, action: NavigateWebTabAction) {
    return ipcRenderer.invoke(DESKTOP_IPC_CHANNELS.navigateWebTab, tabId, action);
  },

  updateViewportLayout(layout: Partial<ViewportLayoutInput>) {
    return ipcRenderer.invoke(DESKTOP_IPC_CHANNELS.updateViewportLayout, layout);
  },

  setModalOverlayActive(active: boolean, sourceId?: string) {
    return ipcRenderer.invoke(
      DESKTOP_IPC_CHANNELS.setModalOverlayActive,
      active,
      sourceId,
    );
  },

  openAccountLoginWindow(role?: AccountRole, label?: string) {
    return ipcRenderer.invoke(
      DESKTOP_IPC_CHANNELS.openAccountLoginWindow,
      role,
      label,
    );
  },

  captureTabScreenshot(tabId: string, options?: TabScreenshotOptions) {
    return ipcRenderer.invoke(
      DESKTOP_IPC_CHANNELS.captureTabScreenshot,
      tabId,
      options,
    );
  },

  getTabReadOnlySummary(tabId: string, maxChars?: number) {
    return ipcRenderer.invoke(
      DESKTOP_IPC_CHANNELS.getTabReadOnlySummary,
      tabId,
      maxChars,
    );
  },

  showNativeNotification(req: NativeNotificationRequest) {
    return ipcRenderer.invoke(DESKTOP_IPC_CHANNELS.showNativeNotification, req);
  },

  setPatrolPaused(paused: boolean) {
    return ipcRenderer.invoke(DESKTOP_IPC_CHANNELS.setPatrolPaused, paused);
  },

  getDesktopPrefs() {
    return ipcRenderer.invoke(DESKTOP_IPC_CHANNELS.getDesktopPrefs);
  },

  setDesktopPrefs(patch: Partial<DesktopPreferences>) {
    return ipcRenderer.invoke(DESKTOP_IPC_CHANNELS.setDesktopPrefs, patch);
  },

  updateDesktopPrefs(patch: Partial<DesktopPreferences>) {
    return ipcRenderer.invoke(DESKTOP_IPC_CHANNELS.updateDesktopPrefs, patch);
  },

  getScheduledWakeupStatus() {
    return ipcRenderer.invoke(DESKTOP_IPC_CHANNELS.getScheduledWakeupStatus);
  },

  configureScheduledWakeup(enabled: boolean, intervalMinutes?: number) {
    return ipcRenderer.invoke(
      DESKTOP_IPC_CHANNELS.configureScheduledWakeup,
      enabled,
      intervalMinutes,
    );
  },

  exportDiagnostics() {
    return ipcRenderer.invoke(DESKTOP_IPC_CHANNELS.exportDiagnostics);
  },

  openInstallDir() {
    return ipcRenderer.invoke(DESKTOP_IPC_CHANNELS.openInstallDir);
  },

  openAvFaq() {
    return ipcRenderer.invoke(DESKTOP_IPC_CHANNELS.openAvFaq);
  },

  retryCoreStart() {
    return ipcRenderer.invoke(DESKTOP_IPC_CHANNELS.retryCoreStart);
  },

  updateTraySignSummary(summary: TraySignSummary | null) {
    return ipcRenderer.invoke(DESKTOP_IPC_CHANNELS.updateTraySignSummary, summary);
  },

  onWakeFromSleep(listener: () => void): () => void {
    if (typeof listener !== 'function') {
      return () => {};
    }
    const handler = (_event: IpcRendererEvent, payload: DesktopEvent) => {
      if (payload && payload.type === 'wake-from-sleep') {
        listener();
      }
    };
    ipcRenderer.on(DESKTOP_IPC_CHANNELS.desktopEvent, handler);
    return () => {
      ipcRenderer.removeListener(DESKTOP_IPC_CHANNELS.desktopEvent, handler);
    };
  },

  confirmExternalUrl(token: string) {
    return ipcRenderer.invoke(DESKTOP_IPC_CHANNELS.confirmExternalUrl, token);
  },

  clearAccountSession(accountKey: string) {
    return ipcRenderer.invoke(DESKTOP_IPC_CHANNELS.clearAccountSession, accountKey);
  },

  openUpdateRelease(url: string) {
    return ipcRenderer.invoke(DESKTOP_IPC_CHANNELS.openUpdateRelease, url);
  },

  downloadAndInstallUpdate(opts: UpdateDownloadRequest) {
    return ipcRenderer.invoke(DESKTOP_IPC_CHANNELS.downloadAndInstallUpdate, opts);
  },

  setZoomFactor(factor: number): number {
    const safe =
      typeof factor === 'number' && Number.isFinite(factor)
        ? Math.min(1.5, Math.max(0.75, factor))
        : 1;
    webFrame.setZoomFactor(safe);
    return safe;
  },

  onDesktopEvent(listener: (event: DesktopEvent) => void): () => void {
    if (typeof listener !== 'function') {
      return () => {};
    }
    const handler = (_event: IpcRendererEvent, payload: DesktopEvent) => {
      listener(payload);
    };
    ipcRenderer.on(DESKTOP_IPC_CHANNELS.desktopEvent, handler);
    return () => {
      ipcRenderer.removeListener(DESKTOP_IPC_CHANNELS.desktopEvent, handler);
    };
  },
};

contextBridge.exposeInMainWorld('tiebaDesktop', desktopApi);
