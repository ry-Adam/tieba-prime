import {
  Menu,
  Notification,
  Tray,
  nativeImage,
  type BrowserWindow,
  type MenuItemConstructorOptions,
  type NativeImage,
} from 'electron';
import type {
  DesktopPreferences,
  NativeNotificationRequest,
  TraySignSummary,
} from '../shared/types';
import { buildTrayMenuTemplate } from './tray-menu';
import { resolveTrayIconPath } from './window-config';

export interface PatrolToggleResult {
  ok: boolean;
  paused?: boolean;
  error?: string;
}

export interface ScheduledWakeupToggleResult {
  ok: boolean;
  enabled?: boolean;
  message?: string;
}

export interface TrayNotifyOptions {
  getMainWindow: () => BrowserWindow | null;
  resourcesPath?: string;
  getPrefs: () => DesktopPreferences;
  updatePrefs: (patch: Partial<DesktopPreferences>) => DesktopPreferences;
  onNavigateRoute: (hashRoute: string) => void;
  onOpenUserDataDir: () => void;
  fetchPatrolPaused?: () => Promise<boolean | null>;
  requestPatrolPaused?: (nextPaused: boolean) => Promise<PatrolToggleResult>;
  getScheduledWakeupCapability?: () => {
    supported: boolean;
    hidden?: boolean;
    message?: string;
  };
  requestScheduledWakeup?: (
    enabled: boolean,
  ) => Promise<ScheduledWakeupToggleResult>;
  onTogglePatrolPaused: (paused: boolean) => void;
  onNotificationClick: (deepLink: Record<string, unknown> | null) => void;
  onRequestQuit: () => void;
}

/**
 * Generates a crisp minimal 16x16 indigo badge icon in memory so the tray works
 * cleanly even before platform-specific .ico/.icns assets are supplied.
 */
function createFallbackTrayIcon(): NativeImage {
  const size = 16;
  const bitmap = Buffer.alloc(size * size * 4);
  for (let y = 0; y < size; y++) {
    for (let x = 0; x < size; x++) {
      const idx = (y * size + x) * 4;
      const inCorner =
        (x < 2 || x >= size - 2) && (y < 2 || y >= size - 2);
      if (inCorner) {
        bitmap[idx] = 0;
        bitmap[idx + 1] = 0;
        bitmap[idx + 2] = 0;
        bitmap[idx + 3] = 0;
        continue;
      }
      // Subtle "T" monogram in white on indigo (#4f46e5 -> BGRA in Electron bitmap).
      const isGlyph =
        (y >= 4 && y <= 5 && x >= 4 && x <= 11) ||
        (y >= 6 && y <= 11 && x >= 7 && x <= 8);
      if (isGlyph) {
        bitmap[idx] = 255;
        bitmap[idx + 1] = 255;
        bitmap[idx + 2] = 255;
        bitmap[idx + 3] = 255;
      } else {
        bitmap[idx] = 229; // B
        bitmap[idx + 1] = 70; // G
        bitmap[idx + 2] = 79; // R
        bitmap[idx + 3] = 255; // A
      }
    }
  }
  return nativeImage.createFromBitmap(bitmap, { width: size, height: size });
}

function loadTrayIcon(resourcesPath?: string): NativeImage {
  const iconPath = resolveTrayIconPath(resourcesPath, __dirname);
  if (iconPath) {
    const img = nativeImage.createFromPath(iconPath);
    if (!img.isEmpty()) {
      const size = img.getSize();
      if (size.width <= 32 && size.height <= 32) {
        return img;
      }
      return img.resize({ width: 32, height: 32 });
    }
  }
  return createFallbackTrayIcon();
}

export class TrayNotificationManager {
  private readonly options: TrayNotifyOptions;
  private tray: Tray | null = null;
  private patrolPaused = false;
  private patrolToggleBusy = false;
  private scheduledWakeupBusy = false;
  private signSummary: TraySignSummary | null = null;
  private quitting = false;
  private shownBackgroundHint = false;
  private readonly activeNotifications = new Set<Notification>();

  constructor(options: TrayNotifyOptions) {
    this.options = options;
  }

  init(): void {
    if (this.tray) return;
    const icon = loadTrayIcon(this.options.resourcesPath);
    const tray = new Tray(icon);
    tray.setToolTip('贴吧 Prime');
    tray.on('click', () => this.showMainWindow());
    tray.on('double-click', () => this.showMainWindow());
    this.tray = tray;
    this.rebuildMenu();
  }

  refreshMenu(): void {
    this.rebuildMenu();
  }

  setSignSummary(summary: TraySignSummary | null): void {
    this.signSummary = summary
      ? {
          loggedIn: Boolean(summary.loggedIn),
          signed: Number.isFinite(summary.signed) ? Math.max(0, Math.floor(summary.signed)) : 0,
          total: Number.isFinite(summary.total) ? Math.max(0, Math.floor(summary.total)) : 0,
          ...(typeof summary.lastCheckedAt === 'string'
            ? { lastCheckedAt: summary.lastCheckedAt }
            : {}),
        }
      : null;
    this.rebuildMenu();
  }

  getSignSummary(): TraySignSummary | null {
    return this.signSummary ? { ...this.signSummary } : null;
  }

  setPatrolPaused(paused: boolean): boolean {
    this.patrolPaused = paused;
    this.rebuildMenu();
    return this.patrolPaused;
  }

  async syncPatrolState(): Promise<boolean | null> {
    if (!this.options.fetchPatrolPaused) return null;
    try {
      const paused = await this.options.fetchPatrolPaused();
      if (typeof paused === 'boolean') {
        if (this.patrolPaused !== paused) {
          this.patrolPaused = paused;
          this.rebuildMenu();
        }
        return paused;
      }
    } catch {
      // Keep current menu state when the local service is still starting or unreachable.
    }
    return null;
  }

  isPatrolPaused(): boolean {
    return this.patrolPaused;
  }

  isQuitting(): boolean {
    return this.quitting;
  }

  prepareQuit(): void {
    this.quitting = true;
  }

  handleWindowClose(event: Electron.Event, win: BrowserWindow): void {
    if (this.quitting || !this.options.getPrefs().closeToTray) {
      return;
    }
    event.preventDefault();
    win.hide();
    this.rebuildMenu();
    if (!this.shownBackgroundHint) {
      this.shownBackgroundHint = true;
      this.showNotification({
        title: '贴吧 Prime 已转入后台',
        body: '窗口已收起到系统托盘，后台巡检与循封将继续运行。',
        sound: false,
      });
    }
  }

  showMainWindow(): void {
    const win = this.options.getMainWindow();
    if (!win || win.isDestroyed()) return;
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
    this.rebuildMenu();
  }

  hideMainWindow(): void {
    const win = this.options.getMainWindow();
    if (!win || win.isDestroyed()) return;
    win.hide();
    this.rebuildMenu();
  }

  showNotification(req: NativeNotificationRequest): { shown: boolean } {
    if (!Notification.isSupported()) {
      return { shown: false };
    }
    const title = (req.title?.trim() || '贴吧 Prime 提醒').slice(0, 120);
    const body = (req.body?.trim() || '').slice(0, 1_000);
    try {
      const notification = new Notification({
        title,
        body,
        silent: req.sound === false,
      });

      this.activeNotifications.add(notification);
      const release = () => {
        this.activeNotifications.delete(notification);
        notification.removeAllListeners();
      };

      notification.on('click', () => {
        this.showMainWindow();
        this.options.onNotificationClick(req.deepLink ?? null);
        release();
      });
      notification.on('close', release);
      notification.on('failed', release);
      notification.show();
      return { shown: true };
    } catch {
      return { shown: false };
    }
  }

  dispose(): void {
    for (const notification of this.activeNotifications) {
      notification.removeAllListeners();
    }
    this.activeNotifications.clear();
    if (this.tray) {
      this.tray.destroy();
      this.tray = null;
    }
  }

  private isMainWindowShown(): boolean {
    const win = this.options.getMainWindow();
    return Boolean(win && !win.isDestroyed() && win.isVisible() && !win.isMinimized());
  }

  private navigateFromTray(hashRoute: string): void {
    this.showMainWindow();
    this.options.onNavigateRoute(hashRoute);
  }

  private async togglePatrolFromTray(): Promise<void> {
    if (this.patrolToggleBusy) return;
    const nextPaused = !this.patrolPaused;

    if (!this.options.requestPatrolPaused) {
      this.patrolPaused = nextPaused;
      this.rebuildMenu();
      this.options.onTogglePatrolPaused(nextPaused);
      return;
    }

    this.patrolToggleBusy = true;
    this.rebuildMenu();
    try {
      const result = await this.options.requestPatrolPaused(nextPaused);
      if (result.ok) {
        const confirmed =
          typeof result.paused === 'boolean' ? result.paused : nextPaused;
        this.patrolPaused = confirmed;
        this.options.onTogglePatrolPaused(confirmed);
        return;
      }
      if (typeof result.paused === 'boolean') {
        this.patrolPaused = result.paused;
      }
      this.showNotification({
        title: nextPaused ? '暂停后台巡检失败' : '恢复后台巡检失败',
        body: result.error?.trim() || '本地服务暂未确认变更，请稍后重试。',
        sound: false,
      });
    } catch (error) {
      const message = error instanceof Error ? error.message : String(error);
      this.showNotification({
        title: nextPaused ? '暂停后台巡检失败' : '恢复后台巡检失败',
        body: message || '无法连接本地服务，请稍后重试。',
        sound: false,
      });
    } finally {
      this.patrolToggleBusy = false;
      this.rebuildMenu();
    }
  }

  private async toggleScheduledWakeupFromTray(nextEnabled: boolean): Promise<void> {
    if (this.scheduledWakeupBusy) return;
    if (!this.options.requestScheduledWakeup) {
      this.options.updatePrefs({ scheduledWakeupEnabled: nextEnabled });
      this.rebuildMenu();
      return;
    }

    this.scheduledWakeupBusy = true;
    this.rebuildMenu();
    try {
      const result = await this.options.requestScheduledWakeup(nextEnabled);
      const confirmed =
        typeof result.enabled === 'boolean'
          ? result.enabled
          : result.ok
            ? nextEnabled
            : this.options.getPrefs().scheduledWakeupEnabled;
      this.options.updatePrefs({ scheduledWakeupEnabled: confirmed });
      if (!result.ok) {
        this.showNotification({
          title: '未能更新省电定时唤醒',
          body: result.message?.trim() || '请稍后重试或检查系统权限。',
          sound: false,
        });
      } else if (result.message?.trim()) {
        this.showNotification({
          title: confirmed ? '已开启省电定时唤醒' : '已关闭省电定时唤醒',
          body: result.message.trim(),
          sound: false,
        });
      }
    } catch {
      this.showNotification({
        title: '未能更新省电定时唤醒',
        body: '暂时无法修改系统定时任务，请稍后重试。',
        sound: false,
      });
    } finally {
      this.scheduledWakeupBusy = false;
      this.rebuildMenu();
    }
  }

  private rebuildMenu(): void {
    if (!this.tray) return;
    const wakeupCapability = this.options.getScheduledWakeupCapability?.();
    const template = buildTrayMenuTemplate({
      isMainWindowShown: this.isMainWindowShown(),
      patrolPaused: this.patrolPaused,
      patrolToggleBusy: this.patrolToggleBusy,
      signSummary: this.signSummary,
      scheduledWakeupBusy: this.scheduledWakeupBusy,
      scheduledWakeupSupported: wakeupCapability?.supported ?? true,
      scheduledWakeupHidden: wakeupCapability?.hidden ?? false,
      scheduledWakeupTooltip: wakeupCapability?.message,
      prefs: this.options.getPrefs(),
      onShowMainWindow: () => this.showMainWindow(),
      onHideMainWindow: () => this.hideMainWindow(),
      onNavigateRoute: (hashRoute) => this.navigateFromTray(hashRoute),
      onOpenSignSummary: () => this.navigateFromTray('#/'),
      onTogglePatrol: () => {
        void this.togglePatrolFromTray();
      },
      onToggleAutoStart: (checked) => {
        this.options.updatePrefs({ autoStart: checked });
        this.rebuildMenu();
      },
      onToggleCloseToTray: (checked) => {
        this.options.updatePrefs({ closeToTray: checked });
        this.rebuildMenu();
      },
      onToggleScheduledWakeup: (checked) => {
        void this.toggleScheduledWakeupFromTray(checked);
      },
      onOpenUserDataDir: () => {
        this.options.onOpenUserDataDir();
      },
      onRequestQuit: () => {
        this.quitting = true;
        this.options.onRequestQuit();
      },
    });
    const menu = Menu.buildFromTemplate(template as MenuItemConstructorOptions[]);
    this.tray.setContextMenu(menu);
  }
}
