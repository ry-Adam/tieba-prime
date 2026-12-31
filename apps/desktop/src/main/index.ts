import path from 'node:path';
import { pathToFileURL } from 'node:url';
import {
  BrowserWindow,
  app,
  powerMonitor,
  session,
  shell,
} from 'electron';
import {
  IPC_CHANNELS,
  type CoreFailureInfo,
  type DesktopActionResult,
  type DesktopEvent,
} from '../shared/types';
import {
  exportDiagnosticsBundle,
  fetchPatrolPausedFromCore,
  openAntivirusFaq,
  openInstallDirectory,
  resolveRouteDeepLink,
  setPatrolPausedOnCore,
  triggerSignCatchUpSilently,
} from './app/actions';
import { configureApplicationMenu } from './app/menus';
import {
  ElectronViewHost,
  isDevMode,
  normalizeFileUrl,
  resolveAllowedDevUiUrl,
  resolveCoreBinaryPathForScheduler,
  resolveFallbackWebFile,
  serverServesHtml,
} from './app/runtime-utils';
import {
  attachDesktopWindowEvents,
  emitEventToMainWindow,
  wireMainWindowSecurityGuards,
} from './app/window-wiring';
import { BrowserTabManager } from './browser-tabs';
import { CdpService } from './cdp-service';
import {
  CoreProcessManager,
  classifyCoreFailure,
  getCoreFailureInfo,
} from './core-process';
import { DiagnosticLogRingBuffer } from './diagnostic-bundle';
import { registerDesktopIpcHandlers } from './ipc';
import {
  configureScheduledWakeup,
  getScheduledWakeupCapability,
  getScheduledWakeupStatus,
} from './os-scheduler';
import { bindPowerMonitorWake } from './power-wake';
import { DesktopPrefsStore, shouldStartMinimized } from './prefs';
import { buildStartupSplashHtml, isExactSplashUrl } from './startup-splash';
import { TrayNotificationManager } from './tray-notify';
import {
  downloadAndInstallUpdate,
  validateUpdateReleaseUrl,
} from './updater';
import { ViewportCoordinator } from './viewport-coordinator';
import {
  APP_DISPLAY_NAME,
  APP_USER_MODEL_ID,
  buildMainWindowOptions,
  handleMainCertificateError,
  hardenDefaultSession,
  resolveAppIconPath,
  shouldHideMenuBar,
  shouldResetAllowedAppOrigin,
} from './window-config';

class DesktopApplication {
  private mainWindow: BrowserWindow | null = null;
  private coreProcess: CoreProcessManager | null = null;
  private coordinator: ViewportCoordinator | null = null;
  private tabManager: BrowserTabManager | null = null;
  private trayManager: TrayNotificationManager | null = null;
  private prefsStore: DesktopPrefsStore | null = null;
  private unregisterPrefsListener: (() => void) | null = null;
  private unregisterIpc: (() => void) | null = null;
  private unregisterPowerWake: (() => void) | null = null;
  private readonly diagnosticLogs = new DiagnosticLogRingBuffer();
  private windowCreatePromise: Promise<void> | null = null;
  private cleanupPromise: Promise<void> | null = null;
  private allowedAppOrigin: string | null = null;
  private allowedAppFileUrl: string | null = null;
  private activeSplashUrl: string | null = null;

  private isSplashSenderUrl(rawUrl: string): boolean {
    return isExactSplashUrl(rawUrl, this.activeSplashUrl);
  }

  private isTrustedMainFrameUrl(rawUrl: string): boolean {
    if (!rawUrl) return false;
    if (this.allowedAppOrigin) {
      try {
        const parsed = new URL(rawUrl);
        if (
          (parsed.protocol === 'http:' || parsed.protocol === 'https:') &&
          parsed.origin === this.allowedAppOrigin
        ) {
          return true;
        }
      } catch {
        // Fall through to reject.
      }
    }
    if (this.allowedAppFileUrl) {
      const normalized = normalizeFileUrl(rawUrl);
      if (normalized && normalized === this.allowedAppFileUrl) {
        return true;
      }
    }
    return false;
  }

  private isNavigationAllowed(rawUrl: string): boolean {
    if (isExactSplashUrl(rawUrl, this.activeSplashUrl)) {
      return true;
    }
    return this.isTrustedMainFrameUrl(rawUrl);
  }

  private setTrustedHttpUrl(rawUrl: string): void {
    const parsed = new URL(rawUrl);
    this.allowedAppOrigin = parsed.origin;
    this.allowedAppFileUrl = null;
    this.activeSplashUrl = null;
  }

  private setTrustedFilePath(filePath: string): void {
    this.allowedAppOrigin = null;
    this.allowedAppFileUrl = normalizeFileUrl(pathToFileURL(filePath).toString());
    this.activeSplashUrl = null;
  }

  private readonly emitEvent = (event: DesktopEvent): void => {
    emitEventToMainWindow(this.mainWindow, IPC_CHANNELS.desktopEvent, event);
  };

  async bootstrap(): Promise<void> {
    app.setName(APP_DISPLAY_NAME);
    if (process.platform === 'win32') {
      app.setAppUserModelId(APP_USER_MODEL_ID);
    }

    const gotLock = app.requestSingleInstanceLock();
    if (!gotLock) {
      app.quit();
      return;
    }

    app.on('second-instance', () => {
      const win = this.mainWindow;
      if (win && !win.isDestroyed()) {
        if (win.isMinimized()) {
          win.restore();
        }
        if (!win.isVisible()) {
          win.show();
        }
        win.focus();
        if (typeof win.moveTop === 'function') {
          win.moveTop();
        }
      }
      this.trayManager?.showMainWindow();
    });

    app.on('activate', () => {
      if (this.cleanupPromise || !app.isReady()) {
        return;
      }
      if (!this.mainWindow || this.mainWindow.isDestroyed()) {
        void this.createMainWindowAndWire();
      } else {
        this.trayManager?.showMainWindow();
      }
    });

    app.on('window-all-closed', () => {
      const shouldQuit =
        this.trayManager?.isQuitting() || !this.prefsStore?.get().closeToTray;
      if (process.platform !== 'darwin' && shouldQuit) {
        app.quit();
      }
    });

    app.on('before-quit', (event) => {
      this.trayManager?.prepareQuit();
      if (!this.cleanupPromise) {
        event.preventDefault();
        this.cleanupPromise = this.shutdown().finally(() => {
          app.quit();
        });
      }
    });

    await app.whenReady();
    hardenDefaultSession(session.defaultSession);
    app.on('certificate-error', (event, _webContents, _url, _error, _certificate, callback) => {
      handleMainCertificateError(event, callback, isDevMode());
    });
    app.on('select-client-certificate', (event, _webContents, _url, _list, callback) => {
      event.preventDefault();
      callback();
    });
    app.on('web-contents-created', (_event, contents) => {
      contents.on('will-attach-webview', (event) => {
        event.preventDefault();
      });
    });
    configureApplicationMenu();
    this.ensureProcessServices();
    await this.createMainWindowAndWire();
  }

  private ensureProcessServices(): {
    prefsStore: DesktopPrefsStore;
    coreProcess: CoreProcessManager;
    trayManager: TrayNotificationManager;
  } {
    if (!this.prefsStore) {
      const prefsStore = new DesktopPrefsStore({
        userDataDir: app.getPath('userData'),
        loginItemApp: app,
      });
      prefsStore.applyCurrentLoginItemSettings();
      this.prefsStore = prefsStore;
    }

    if (!this.coreProcess) {
      const coreProcess = new CoreProcessManager({
        userDataDir: app.getPath('userData'),
        resourcesPath: process.resourcesPath,
        isPackaged: app.isPackaged,
        onLog: (source, text) => {
          this.diagnosticLogs.push(source, text, coreProcess.getRuntimeSecrets());
        },
        onStatusChange: (status, message, connection, failure) => {
          if (shouldResetAllowedAppOrigin(status)) {
            this.allowedAppOrigin = null;
          }
          this.emitEvent({
            type: 'core-status',
            status,
            message,
            failure,
            connection,
          });
          if (status === 'ready') {
            void this.trayManager?.syncPatrolState();
          }
        },
      });
      this.coreProcess = coreProcess;
    }

    const prefsStore = this.prefsStore;
    const schedulerBase = () => ({
      binaryPath: resolveCoreBinaryPathForScheduler(__dirname, process.resourcesPath),
      resourcesPath: process.resourcesPath,
      execPath: process.execPath,
      env: process.env,
      argv: process.argv,
    });

    if (!this.trayManager) {
      const trayManager = new TrayNotificationManager({
        getMainWindow: () => this.mainWindow,
        resourcesPath: process.resourcesPath,
        getPrefs: () => prefsStore.get(),
        updatePrefs: (patch) => prefsStore.update(patch),
        onNavigateRoute: (hashRoute) => {
          const win = this.mainWindow;
          if (!win || win.isDestroyed() || win.webContents.isDestroyed()) return;
          const deepLink = resolveRouteDeepLink(hashRoute);
          if (deepLink) {
            this.emitEvent({ type: 'notification-click', deepLink });
          }
        },
        onOpenUserDataDir: () => {
          void shell.openPath(app.getPath('userData'));
        },
        fetchPatrolPaused: () => fetchPatrolPausedFromCore(this.coreProcess),
        requestPatrolPaused: (nextPaused) => setPatrolPausedOnCore(this.coreProcess, nextPaused),
        getScheduledWakeupCapability: () => getScheduledWakeupCapability(schedulerBase()),
        requestScheduledWakeup: async (nextEnabled) => {
          const currentPrefs = prefsStore.get();
          const status = await configureScheduledWakeup(
            nextEnabled,
            currentPrefs.scheduledWakeupIntervalMinutes,
            {
              ...schedulerBase(),
              dataDir: app.getPath('userData'),
              defaultIntervalMinutes: currentPrefs.scheduledWakeupIntervalMinutes,
            },
          );
          return {
            ok: status.ok !== false && status.supported && status.enabled === nextEnabled,
            enabled: status.enabled,
            message: status.message,
          };
        },
        onTogglePatrolPaused: (paused) => {
          this.emitEvent({ type: 'patrol-paused-changed', paused });
        },
        onNotificationClick: (deepLink) => {
          this.emitEvent({ type: 'notification-click', deepLink });
        },
        onRequestQuit: () => {
          app.quit();
        },
      });
      trayManager.init();
      this.trayManager = trayManager;
    }

    const trayManager = this.trayManager;
    if (!this.unregisterPrefsListener) {
      this.unregisterPrefsListener = prefsStore.onChange(() => {
        trayManager.refreshMenu();
      });
    }

    if (!this.unregisterPowerWake) {
      this.unregisterPowerWake = bindPowerMonitorWake(powerMonitor, () => {
        this.diagnosticLogs.push('app', 'system resumed or unlocked');
        this.emitEvent({ type: 'wake-from-sleep', timestamp: Date.now() });
        void triggerSignCatchUpSilently(this.coreProcess, this.diagnosticLogs);
      });
    }

    return {
      prefsStore,
      coreProcess: this.coreProcess,
      trayManager,
    };
  }

  private teardownWindowResources(): void {
    this.unregisterIpc?.();
    this.unregisterIpc = null;
    this.tabManager?.disposeAll();
    this.tabManager = null;
    this.coordinator?.disposeAll();
    this.coordinator = null;
  }

  private createMainWindowAndWire(): Promise<void> {
    if (this.windowCreatePromise) {
      return this.windowCreatePromise;
    }
    const task = this.createMainWindowAndWireImpl().finally(() => {
      this.windowCreatePromise = null;
    });
    this.windowCreatePromise = task;
    return task;
  }

  private async createMainWindowAndWireImpl(): Promise<void> {
    this.teardownWindowResources();
    const { prefsStore, coreProcess, trayManager } = this.ensureProcessServices();
    const preloadPath = path.resolve(__dirname, '../preload/index.js');
    const startMinimized = shouldStartMinimized(process.argv, prefsStore.get());
    const devMode = isDevMode();

    const iconPath = resolveAppIconPath(process.resourcesPath, __dirname, process.platform);
    const win = new BrowserWindow(
      buildMainWindowOptions({
        platform: process.platform,
        preloadPath,
        iconPath,
        title: APP_DISPLAY_NAME,
      }),
    );
    this.mainWindow = win;
    if (shouldHideMenuBar(process.platform)) {
      win.setMenuBarVisibility(false);
    }

    wireMainWindowSecurityGuards({
      win,
      devMode,
      isNavigationAllowed: (url) => this.isNavigationAllowed(url),
      onExternalUrl: (url) => {
        this.tabManager?.requestExternalUrlConfirmation(url, 'main-window');
      },
    });

    const viewHost = new ElectronViewHost(win);

    const coordinator = new ViewportCoordinator({
      host: viewHost,
      onSnapshotChange: (snapshot) => {
        this.emitEvent({
          type: 'modal-snapshot',
          tabId: snapshot.tabId,
          dataUrl: snapshot.dataUrl,
          modalCount: snapshot.modalCount,
        });
      },
      onActiveTabChange: (tabId) => {
        this.emitEvent({ type: 'active-tab-changed', tabId });
      },
    });
    this.coordinator = coordinator;

    const tabManager = new BrowserTabManager({
      mainWindow: win,
      coordinator,
      viewBinder: viewHost,
      coreProcess,
      fetchAccountCookies: (accountId, timeoutMs) =>
        coreProcess.fetchDesktopAccountCookies(accountId, timeoutMs),
      userDataDir: app.getPath('userData'),
      isPackaged: app.isPackaged,
      emitEvent: this.emitEvent,
    });
    this.tabManager = tabManager;

    const cdpService = new CdpService({
      getWebContents: (tabId) => tabManager.getWebContents(tabId),
      isLoginTab: (tabId) => tabManager.isLoginTab(tabId),
    });

    attachDesktopWindowEvents({
      win,
      startMinimized,
      onResize: () => coordinator.handleWindowResize(),
      onRefreshTray: () => trayManager.refreshMenu(),
      onClose: (event) => {
        trayManager.handleWindowClose(event, win);
      },
      onClosed: () => {
        if (this.mainWindow === win) {
          this.mainWindow = null;
          this.teardownWindowResources();
        }
      },
    });

    const schedulerOptions = () => ({
      binaryPath: resolveCoreBinaryPathForScheduler(__dirname, process.resourcesPath),
      dataDir: app.getPath('userData'),
      resourcesPath: process.resourcesPath,
      execPath: process.execPath,
      env: process.env,
      argv: process.argv,
      defaultIntervalMinutes: prefsStore.get().scheduledWakeupIntervalMinutes,
    });

    this.unregisterIpc?.();
    this.unregisterIpc = registerDesktopIpcHandlers({
      getMainWindow: () => this.mainWindow,
      isTrustedSenderUrl: (url) => this.isTrustedMainFrameUrl(url),
      isSplashSenderUrl: (url) => this.isSplashSenderUrl(url),
      coreProcess,
      coordinator,
      tabManager,
      cdpService,
      trayManager,
      prefsStore,
      getScheduledWakeupStatus: () => getScheduledWakeupStatus(schedulerOptions()),
      configureScheduledWakeup: (enabled, intervalMinutes) =>
        configureScheduledWakeup(enabled, intervalMinutes, schedulerOptions()),
      exportDiagnostics: () =>
        exportDiagnosticsBundle(this.coreProcess, this.mainWindow, this.diagnosticLogs),
      openInstallDir: () => openInstallDirectory(),
      openAvFaq: () => openAntivirusFaq(__dirname),
      retryCoreStart: () => this.retryStartCoreAndLoad(win),
      openUpdateRelease: async (url: string) => {
        const parsed = validateUpdateReleaseUrl(url);
        await shell.openExternal(parsed.href);
      },
      downloadAndInstallUpdate: (opts) =>
        downloadAndInstallUpdate(opts, {
          downloadsDir: app.getPath('downloads'),
          emitProgress: (event) => this.emitEvent(event),
          openPath: (filePath) => shell.openPath(filePath),
          showItemInFolder: (filePath) => shell.showItemInFolder(filePath),
        }),
      emitEvent: this.emitEvent,
    });

    if (coreProcess.getStatus() === 'ready') {
      try {
        await this.loadMainUiFromConnection(win, coreProcess.getConnectionInfo());
        return;
      } catch {
        // Fall through to full startCoreAndLoadUi retry if connection state is stale.
      }
    }

    await this.startCoreAndLoadUi(win);
  }

  private async loadMainUiFromConnection(
    win: BrowserWindow,
    connection: { baseUrl: string },
  ): Promise<DesktopActionResult> {
    const devUiUrl = resolveAllowedDevUiUrl(app.isPackaged, process.env.TIEBA_PRIME_DEV_UI_URL);
    if (devUiUrl) {
      this.setTrustedHttpUrl(devUiUrl);
      await win.loadURL(devUiUrl);
      return { ok: true };
    }

    if (await serverServesHtml(connection.baseUrl)) {
      const appUrl = `${connection.baseUrl}/`;
      this.setTrustedHttpUrl(appUrl);
      await win.loadURL(appUrl);
      return { ok: true };
    }

    const fallbackFile = await resolveFallbackWebFile(__dirname);
    if (fallbackFile) {
      this.setTrustedFilePath(fallbackFile);
      await win.loadFile(fallbackFile);
      return { ok: true };
    }

    const missingUiFailure: CoreFailureInfo = {
      category: 'missing_or_quarantined',
      title: '后台组件似乎被安全软件拦截',
      description:
        '本地服务已启动，但没有找到界面资源文件。请检查安全软件的隔离区，或重新安装贴吧 Prime。',
    };
    this.allowedAppOrigin = null;
    this.allowedAppFileUrl = null;
    const missingUiSplashUrl = buildStartupSplashHtml({ failure: missingUiFailure });
    this.activeSplashUrl = missingUiSplashUrl;
    await win.loadURL(missingUiSplashUrl);
    return { ok: false, error: missingUiFailure.title };
  }

  private async startCoreAndLoadUi(win: BrowserWindow): Promise<DesktopActionResult> {
    const coreProcess = this.coreProcess;
    if (!coreProcess) {
      const failure = getCoreFailureInfo('unexpected_exit');
      return { ok: false, error: failure.title };
    }

    // Show immediate Chinese startup splash while local core boots.
    this.allowedAppOrigin = null;
    this.allowedAppFileUrl = null;
    const bootingSplashUrl = buildStartupSplashHtml({ message: '正在启动本地服务，请稍候…' });
    this.activeSplashUrl = bootingSplashUrl;
    await win.loadURL(bootingSplashUrl);

    try {
      const connection = await coreProcess.start();
      return await this.loadMainUiFromConnection(win, connection);
    } catch (error) {
      const failure = classifyCoreFailure(error);
      this.diagnosticLogs.push(
        'app',
        `core startup failed category=${failure.category}`,
        coreProcess.getRuntimeSecrets(),
      );
      this.allowedAppOrigin = null;
      this.allowedAppFileUrl = null;
      const failureSplashUrl = buildStartupSplashHtml({ failure });
      this.activeSplashUrl = failureSplashUrl;
      await win.loadURL(failureSplashUrl);
      return { ok: false, error: failure.title };
    }
  }

  private async retryStartCoreAndLoad(win: BrowserWindow): Promise<DesktopActionResult> {
    if (!this.coreProcess) {
      return { ok: false, error: getCoreFailureInfo('unexpected_exit').title };
    }
    this.diagnosticLogs.push('app', 'user clicked retry core start');
    await this.coreProcess.stop().catch(() => {});
    return this.startCoreAndLoadUi(win);
  }

  private async shutdown(): Promise<void> {
    this.unregisterPowerWake?.();
    this.unregisterPowerWake = null;
    this.unregisterPrefsListener?.();
    this.unregisterPrefsListener = null;
    this.teardownWindowResources();
    this.trayManager?.dispose();
    this.trayManager = null;
    await this.coreProcess?.stop();
    this.coreProcess = null;
  }
}

const application = new DesktopApplication();
void application.bootstrap();
