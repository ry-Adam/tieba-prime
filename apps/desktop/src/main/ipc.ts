import { ipcMain, type BrowserWindow, type IpcMainInvokeEvent } from 'electron';
import {
  IPC_CHANNELS,
  type AccountRole,
  type DesktopActionResult,
  type DesktopEvent,
  type DesktopPreferences,
  type DiagnosticExportResult,
  type NativeNotificationRequest,
  type NavigateWebTabAction,
  type OpenWebTabRequest,
  type ScheduledWakeupStatus,
  type TabScreenshotOptions,
  type TraySignSummary,
  type UpdateDownloadRequest,
  type UpdateDownloadResult,
  type ViewportLayoutInput,
} from '../shared/types';
import type { BrowserTabManager } from './browser-tabs';
import type { CdpService } from './cdp-service';
import type { CoreProcessManager } from './core-process';
import {
  configureScheduledWakeup as defaultConfigureScheduledWakeup,
  getScheduledWakeupStatus as defaultGetScheduledWakeupStatus,
  normalizeWakeupIntervalMinutes,
} from './os-scheduler';
import type { DesktopPrefsStore } from './prefs';
import type { TrayNotificationManager } from './tray-notify';
import type { ViewportCoordinator } from './viewport-coordinator';

export interface IpcDependencies {
  getMainWindow: () => BrowserWindow | null;
  isTrustedSenderUrl: (url: string) => boolean;
  isSplashSenderUrl?: (url: string) => boolean;
  coreProcess: CoreProcessManager;
  coordinator: ViewportCoordinator;
  tabManager: BrowserTabManager;
  cdpService: CdpService;
  trayManager: TrayNotificationManager;
  prefsStore: DesktopPrefsStore;
  getScheduledWakeupStatus?: () => Promise<ScheduledWakeupStatus>;
  configureScheduledWakeup?: (
    enabled: boolean,
    intervalMinutes?: number,
  ) => Promise<ScheduledWakeupStatus>;
  exportDiagnostics?: () => Promise<DiagnosticExportResult>;
  openInstallDir?: () => Promise<DesktopActionResult>;
  openAvFaq?: () => Promise<DesktopActionResult>;
  retryCoreStart?: () => Promise<DesktopActionResult>;
  openUpdateRelease?: (url: string) => Promise<void>;
  downloadAndInstallUpdate?: (
    opts: UpdateDownloadRequest,
  ) => Promise<UpdateDownloadResult>;
  emitEvent: (event: DesktopEvent) => void;
}

const VALID_ROLES = new Set<AccountRole>(['moderator', 'crawler', 'reader']);
const MAX_NOTIFICATION_TITLE_CHARS = 120;
const MAX_NOTIFICATION_BODY_CHARS = 1_000;
const MAX_TAB_LABEL_CHARS = 80;
const MAX_TAB_ID_CHARS = 128;

function assertMainWindowSender(
  event: IpcMainInvokeEvent,
  getMainWindow: () => BrowserWindow | null,
  isTrustedSenderUrl: (url: string) => boolean,
): void {
  const win = getMainWindow();
  if (!win || win.isDestroyed() || event.sender !== win.webContents) {
    throw new Error('拒绝来自非主界面的桌面指令调用');
  }
  const frame = event.senderFrame;
  if (!frame || frame !== win.webContents.mainFrame) {
    throw new Error('拒绝来自子框架的桌面指令调用');
  }
  if (!isTrustedSenderUrl(frame.url)) {
    throw new Error('拒绝来自未受信任页面的桌面指令调用');
  }
}

function assertValidTabId(tabId: unknown): string {
  if (typeof tabId !== 'string' || !tabId.trim() || tabId.length > MAX_TAB_ID_CHARS) {
    throw new Error('标签编号格式无效');
  }
  return tabId;
}

function isPlainObject(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

const MAX_DEEP_LINK_KEYS = 12;
const MAX_DEEP_LINK_STRING_CHARS = 256;
const DEEP_LINK_KEY_PATTERN = /^[a-zA-Z0-9_-]{1,32}$/;
const FORBIDDEN_KEYS = new Set(['__proto__', 'constructor', 'prototype']);

function sanitizeNotificationDeepLink(
  raw: unknown,
): Record<string, unknown> | null {
  if (!isPlainObject(raw)) {
    return null;
  }
  const entries = Object.entries(raw);
  if (entries.length > MAX_DEEP_LINK_KEYS) {
    return null;
  }
  const cleaned: Record<string, unknown> = {};
  for (const [key, value] of entries) {
    if (FORBIDDEN_KEYS.has(key) || !DEEP_LINK_KEY_PATTERN.test(key)) {
      continue;
    }
    if (typeof value === 'string') {
      if (/[\x00-\x1f\x7f]/.test(value)) continue;
      cleaned[key] = value.slice(0, MAX_DEEP_LINK_STRING_CHARS);
    } else if (typeof value === 'number' && Number.isFinite(value)) {
      cleaned[key] = value;
    } else if (typeof value === 'boolean' || value === null) {
      cleaned[key] = value;
    }
  }
  return Object.keys(cleaned).length > 0 ? cleaned : null;
}

function normalizeRole(role: unknown): AccountRole | undefined {
  if (typeof role === 'string' && VALID_ROLES.has(role as AccountRole)) {
    return role as AccountRole;
  }
  return undefined;
}

export function registerDesktopIpcHandlers(deps: IpcDependencies): () => void {
  const {
    getMainWindow,
    isTrustedSenderUrl,
    coreProcess,
    coordinator,
    tabManager,
    cdpService,
    trayManager,
    prefsStore,
    emitEvent,
  } = deps;

  const registeredChannels: string[] = [];

  const handle = <TArgs extends unknown[], TResult>(
    channel: string,
    fn: (...args: TArgs) => TResult | Promise<TResult>,
    options?: { allowSplashSender?: boolean },
  ) => {
    registeredChannels.push(channel);
    ipcMain.handle(channel, async (event, ...args) => {
      assertMainWindowSender(
        event,
        getMainWindow,
        (url) =>
          isTrustedSenderUrl(url) ||
          Boolean(options?.allowSplashSender && deps.isSplashSenderUrl?.(url)),
      );
      return fn(...(args as TArgs));
    });
  };

  handle(IPC_CHANNELS.getServerConnection, () => coreProcess.getConnectionInfo());

  handle(IPC_CHANNELS.openWebTab, (req: OpenWebTabRequest) => {
    if (!isPlainObject(req) || typeof req.url !== 'string') {
      throw new Error('缺少网页地址参数');
    }
    const label =
      typeof req.label === 'string'
        ? req.label.trim().slice(0, MAX_TAB_LABEL_CHARS) || undefined
        : undefined;
    const tabId =
      typeof req.tabId === 'string' && req.tabId.trim()
        ? req.tabId.trim().slice(0, MAX_TAB_ID_CHARS)
        : undefined;
    const accountKey =
      typeof req.accountKey === 'string' && req.accountKey.trim()
        ? req.accountKey.trim().slice(0, 128)
        : undefined;
    if (!accountKey || accountKey.toLowerCase() === 'default') {
      throw new Error('打开内嵌贴吧页面必须指定具体账号');
    }
    return tabManager.openTab({
      url: req.url,
      tabId,
      accountKey,
      label,
      role: normalizeRole(req.role),
      activate: typeof req.activate === 'boolean' ? req.activate : undefined,
      isLoginTab: false,
    });
  });

  handle(IPC_CHANNELS.switchWebTab, (tabId: string | null) => {
    if (tabId !== null) {
      return tabManager.switchTab(assertValidTabId(tabId));
    }
    return tabManager.switchTab(null);
  });

  handle(IPC_CHANNELS.closeWebTab, (tabId: string) => {
    return tabManager.closeTab(assertValidTabId(tabId));
  });

  handle(
    IPC_CHANNELS.navigateWebTab,
    (tabId: string, action: NavigateWebTabAction) => {
      const validId = assertValidTabId(tabId);
      if (!isPlainObject(action) && typeof action !== 'string') {
        throw new Error('导航指令格式无效');
      }
      return tabManager.navigateTab(validId, action);
    },
  );

  handle(
    IPC_CHANNELS.updateViewportLayout,
    (layout: Partial<ViewportLayoutInput>) => {
      if (layout !== undefined && layout !== null && !isPlainObject(layout)) {
        throw new Error('视口布局参数无效');
      }
      return coordinator.updateLayout(layout ?? {});
    },
  );

  handle(
    IPC_CHANNELS.setModalOverlayActive,
    (active: boolean, sourceId?: string) => {
      return coordinator.setModalOverlayActive(
        Boolean(active),
        typeof sourceId === 'string' && sourceId.trim() ? sourceId.trim() : undefined,
      );
    },
  );

  handle(
    IPC_CHANNELS.openAccountLoginWindow,
    (role?: AccountRole, label?: string) => {
      const safeLabel =
        typeof label === 'string'
          ? label.trim().slice(0, MAX_TAB_LABEL_CHARS) || undefined
          : undefined;
      return tabManager.openLoginTab(
        normalizeRole(role) ?? 'moderator',
        safeLabel,
      );
    },
  );

  handle(
    IPC_CHANNELS.captureTabScreenshot,
    (tabId: string, options?: TabScreenshotOptions) => {
      const validId = assertValidTabId(tabId);
      const safeOptions = isPlainObject(options) ? options : undefined;
      return cdpService.captureFullPageScreenshot(validId, safeOptions);
    },
  );

  handle(
    IPC_CHANNELS.getTabReadOnlySummary,
    (tabId: string, maxChars?: number) => {
      const validId = assertValidTabId(tabId);
      const safeMax =
        typeof maxChars === 'number' && Number.isFinite(maxChars) && maxChars > 0
          ? maxChars
          : undefined;
      return cdpService.getReadOnlyPageSummary(validId, safeMax);
    },
  );

  handle(IPC_CHANNELS.showNativeNotification, (req: NativeNotificationRequest) => {
    if (!isPlainObject(req) || typeof req.title !== 'string') {
      throw new Error('通知内容格式无效');
    }
    const deepLink = sanitizeNotificationDeepLink(req.deepLink);
    return trayManager.showNotification({
      title: req.title.slice(0, MAX_NOTIFICATION_TITLE_CHARS),
      body:
        typeof req.body === 'string'
          ? req.body.slice(0, MAX_NOTIFICATION_BODY_CHARS)
          : '',
      deepLink,
      sound: typeof req.sound === 'boolean' ? req.sound : undefined,
    });
  });

  handle(IPC_CHANNELS.setPatrolPaused, (paused: boolean) => {
    if (typeof paused !== 'boolean') {
      throw new Error('巡检开关参数无效');
    }
    const next = trayManager.setPatrolPaused(paused);
    emitEvent({ type: 'patrol-paused-changed', paused: next });
    return { paused: next };
  });

  handle(IPC_CHANNELS.getDesktopPrefs, () => prefsStore.get());

  const applyDesktopPrefsPatch = (patch: Partial<DesktopPreferences>) => {
    if (!isPlainObject(patch)) {
      throw new Error('桌面偏好设置参数无效');
    }
    const safePatch: Partial<DesktopPreferences> = {};
    if (typeof patch.autoStart === 'boolean') {
      safePatch.autoStart = patch.autoStart;
    }
    if (typeof patch.startMinimizedToTray === 'boolean') {
      safePatch.startMinimizedToTray = patch.startMinimizedToTray;
    }
    if (typeof patch.closeToTray === 'boolean') {
      safePatch.closeToTray = patch.closeToTray;
    }
    // Scheduler state may only be mutated via configureScheduledWakeup.
    const next = prefsStore.update(safePatch);
    if (typeof trayManager.refreshMenu === 'function') {
      trayManager.refreshMenu();
    }
    return next;
  };

  handle(IPC_CHANNELS.setDesktopPrefs, applyDesktopPrefsPatch);
  handle(IPC_CHANNELS.updateDesktopPrefs, applyDesktopPrefsPatch);

  handle(
    IPC_CHANNELS.exportDiagnostics,
    async (): Promise<DiagnosticExportResult> => {
      if (!deps.exportDiagnostics) {
        return {
          ok: false,
          message: '当前版本暂不支持导出诊断日志。',
        };
      }
      return deps.exportDiagnostics();
    },
    { allowSplashSender: true },
  );

  handle(
    IPC_CHANNELS.openInstallDir,
    async (): Promise<DesktopActionResult> => {
      if (!deps.openInstallDir) {
        return { ok: false, error: '当前环境无法打开安装目录。' };
      }
      return deps.openInstallDir();
    },
    { allowSplashSender: true },
  );

  handle(
    IPC_CHANNELS.openAvFaq,
    async (): Promise<DesktopActionResult> => {
      if (!deps.openAvFaq) {
        return { ok: false, error: '当前环境无法打开排查说明。' };
      }
      return deps.openAvFaq();
    },
    { allowSplashSender: true },
  );

  handle(
    IPC_CHANNELS.retryCoreStart,
    async (): Promise<DesktopActionResult> => {
      if (!deps.retryCoreStart) {
        return { ok: false, error: '暂时无法重试启动。' };
      }
      return deps.retryCoreStart();
    },
    { allowSplashSender: true },
  );

  handle(
    IPC_CHANNELS.updateTraySignSummary,
    (summary: TraySignSummary | null): { ok: boolean } => {
      if (summary === null || summary === undefined) {
        trayManager.setSignSummary(null);
        return { ok: true };
      }
      if (
        !isPlainObject(summary) ||
        typeof summary.loggedIn !== 'boolean' ||
        typeof summary.signed !== 'number' ||
        !Number.isFinite(summary.signed) ||
        summary.signed < 0 ||
        typeof summary.total !== 'number' ||
        !Number.isFinite(summary.total) ||
        summary.total < 0
      ) {
        throw new Error('签到汇总参数无效');
      }
      trayManager.setSignSummary({
        loggedIn: summary.loggedIn,
        signed: Math.floor(summary.signed),
        total: Math.floor(summary.total),
        ...(typeof summary.lastCheckedAt === 'string'
          ? { lastCheckedAt: summary.lastCheckedAt.slice(0, 64) }
          : {}),
      });
      return { ok: true };
    },
  );

  handle(IPC_CHANNELS.getScheduledWakeupStatus, () => {
    if (deps.getScheduledWakeupStatus) {
      return deps.getScheduledWakeupStatus();
    }
    return defaultGetScheduledWakeupStatus({
      defaultIntervalMinutes: prefsStore.get().scheduledWakeupIntervalMinutes,
    });
  });

  handle(
    IPC_CHANNELS.configureScheduledWakeup,
    async (enabled: boolean, intervalMinutes?: number) => {
      if (typeof enabled !== 'boolean') {
        throw new Error('定时唤醒开关参数无效');
      }
      const nextInterval =
        typeof intervalMinutes === 'number'
          ? normalizeWakeupIntervalMinutes(
              intervalMinutes,
              prefsStore.get().scheduledWakeupIntervalMinutes,
            )
          : prefsStore.get().scheduledWakeupIntervalMinutes;

      const status = deps.configureScheduledWakeup
        ? await deps.configureScheduledWakeup(enabled, nextInterval)
        : await defaultConfigureScheduledWakeup(enabled, nextInterval, {
            defaultIntervalMinutes: nextInterval,
          });

      prefsStore.update({
        scheduledWakeupEnabled: status.enabled,
        scheduledWakeupIntervalMinutes: status.intervalMinutes,
      });
      return status;
    },
  );

  handle(IPC_CHANNELS.confirmExternalUrl, (token: string) => {
    if (typeof token !== 'string' || !/^[a-f0-9]{16,128}$/i.test(token.trim())) {
      throw new Error('链接确认令牌无效');
    }
    return tabManager.confirmExternalUrl(token.trim());
  });

  handle(IPC_CHANNELS.clearAccountSession, (accountKey: string) => {
    if (typeof accountKey !== 'string' || !accountKey.trim() || accountKey.trim().length > 128) {
      throw new Error('指定的账号空间不能为空');
    }
    return tabManager.clearAccountSession(accountKey);
  });

  handle(IPC_CHANNELS.openUpdateRelease, async (url: string): Promise<void> => {
    if (typeof url !== 'string' || !url.trim()) {
      throw new Error('发布页地址不能为空');
    }
    if (!deps.openUpdateRelease) {
      throw new Error('当前环境不支持打开更新发布页');
    }
    await deps.openUpdateRelease(url);
  });

  handle(
    IPC_CHANNELS.downloadAndInstallUpdate,
    async (opts: UpdateDownloadRequest): Promise<UpdateDownloadResult> => {
      if (
        !isPlainObject(opts) ||
        typeof opts.downloadUrl !== 'string' ||
        typeof opts.fileName !== 'string'
      ) {
        throw new Error('更新下载参数无效');
      }
      if (!deps.downloadAndInstallUpdate) {
        return { ok: false, error: '当前环境不支持自动下载更新' };
      }
      return deps.downloadAndInstallUpdate(opts);
    },
  );

  return () => {
    for (const channel of registeredChannels) {
      ipcMain.removeHandler(channel);
    }
  };
}
