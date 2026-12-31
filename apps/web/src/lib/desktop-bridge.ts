/**
 * 桌面壳桥接。
 *
 * 接口形状与 apps/desktop/src/shared/types.ts 的 TiebaDesktopAPI 对齐；网页端与安卓端没有
 * window.tiebaDesktop，所有方法都会安全地退化（返回 null 或改用系统浏览器）。
 *
 * 桌面壳同一时刻只显示一个内嵌网页，因此布局同步是声明式的：
 *   - 网页区域尺寸变化       -> syncViewport({ contentRect })
 *   - 右侧抽屉盖住网页的宽度 -> syncViewport({ rightDrawerWidth })，网页收缩让位
 *   - 弹窗 / 看图 / 万能框    -> setModal(id, true)，网页换成静态快照并隐藏
 */
import type { Account, AccountRole } from './types';

export interface DesktopServerConnection {
  baseUrl: string;
  wsUrl: string;
  token: string | null;
  mode: 'desktop_local' | 'dev_external';
  version?: string;
  managed: boolean;
}

export interface DesktopRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface DesktopLayout {
  activeWebTabId: string | null;
  contentRect: DesktopRect;
  rightDrawerWidth: number;
}

export interface DesktopWebTab {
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

export interface OpenWebTabOptions {
  tabId?: string;
  url: string;
  accountKey?: string;
  label?: string;
  role?: AccountRole;
  activate?: boolean;
  isLoginTab?: boolean;
}

export type WebTabAction =
  | { type: 'url'; url: string }
  | { type: 'back' }
  | { type: 'forward' }
  | { type: 'reload' }
  | { type: 'stop' };

export interface DesktopScreenshot {
  dataUrl: string;
  width: number;
  height: number;
  fullPage: boolean;
  url: string;
  title: string;
}

export interface DesktopLink {
  kind: 'user' | 'thread' | 'forum' | 'other';
  url: string;
  tid?: number;
  pid?: number;
  fid?: number;
  fname?: string;
  userName?: string;
  portrait?: string;
}

export interface DesktopContextPayload {
  tabId: string;
  url: string;
  pageUrl: string;
  parsed: DesktopLink;
  selectionText?: string;
  targetAccountKey?: string;
}

export interface DesktopPreferences {
  autoStart: boolean;
  startMinimizedToTray: boolean;
  closeToTray: boolean;
  scheduledWakeupEnabled: boolean;
  scheduledWakeupIntervalMinutes: number;
}

export interface TraySignSummary {
  loggedIn: boolean;
  signed: number;
  total: number;
  lastCheckedAt?: string;
}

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

export type DesktopEvent =
  | { type: 'tab-updated'; tab: DesktopWebTab }
  | { type: 'tab-closed'; tabId: string }
  | { type: 'active-tab-changed'; tabId: string | null }
  | { type: 'modal-snapshot'; tabId: string | null; dataUrl: string | null; modalCount: number }
  | { type: 'account-synced'; account: Record<string, unknown>; role: AccountRole; tabId: string }
  | { type: 'account-sync-error'; message: string; tabId: string }
  | {
      type: 'context-action';
      action:
        | 'open_user_profile'
        | 'open_thread_reader'
        | 'capture_screenshot'
        | 'send_to_rule_test'
        | 'reopen_with_account';
      payload: DesktopContextPayload;
    }
  | { type: 'notification-click'; deepLink: Record<string, unknown> | null }
  | { type: 'patrol-paused-changed'; paused: boolean }
  | {
      type: 'core-status';
      status: 'starting' | 'ready' | 'restarting' | 'error' | 'stopped';
      message?: string;
      failure?: CoreFailureInfo;
      connection?: DesktopServerConnection;
    }
  | { type: 'wake-from-sleep'; timestamp: number }
  | { type: 'external-url-request'; token: string; url: string; host: string; tabId?: string; accountKey?: string }
  | {
      type: 'update-progress';
      phase: 'downloading' | 'verifying' | 'launching' | 'done' | 'error';
      downloaded: number;
      total: number;
      percent: number;
      message?: string;
    };

export interface DesktopUpdateDownloadOptions {
  downloadUrl: string;
  fileName: string;
  checksumsUrl?: string | null;
  expectedAssetName?: string | null;
}

export interface DesktopUpdateDownloadResult {
  ok: boolean;
  savedPath?: string;
  verifiedSha256?: boolean;
  launched?: boolean;
  error?: string;
}

export interface TiebaDesktopBridge {
  readonly isDesktop: true;
  readonly platform: string;
  getServerConnection(): Promise<DesktopServerConnection>;
  openWebTab(req: OpenWebTabOptions): Promise<DesktopWebTab>;
  switchWebTab(tabId: string | null): Promise<{ activeWebTabId: string | null }>;
  closeWebTab(tabId: string): Promise<{ closed: boolean }>;
  navigateWebTab(tabId: string, action: string | WebTabAction): Promise<{ ok: boolean }>;
  updateViewportLayout(layout: Partial<DesktopLayout>): Promise<unknown>;
  setModalOverlayActive(active: boolean, sourceId?: string): Promise<unknown>;
  openAccountLoginWindow(role?: AccountRole, label?: string): Promise<DesktopWebTab>;
  captureTabScreenshot(tabId: string, options?: { fullPage?: boolean }): Promise<DesktopScreenshot>;
  getTabReadOnlySummary(
    tabId: string,
    maxChars?: number,
  ): Promise<{ url: string; title: string; textExcerpt: string; truncated: boolean }>;
  showNativeNotification(req: {
    title: string;
    body: string;
    deepLink?: Record<string, unknown> | null;
    sound?: boolean;
  }): Promise<{ shown: boolean }>;
  setPatrolPaused(paused: boolean): Promise<{ paused: boolean }>;
  getDesktopPrefs?(): Promise<DesktopPreferences>;
  updateDesktopPrefs?(patch: Partial<DesktopPreferences>): Promise<DesktopPreferences>;
  exportDiagnostics?(): Promise<DiagnosticExportResult>;
  openInstallDir?(): Promise<DesktopActionResult>;
  openAvFaq?(): Promise<DesktopActionResult>;
  retryCoreStart?(): Promise<DesktopActionResult>;
  updateTraySignSummary?(summary: TraySignSummary | null): Promise<{ ok: boolean }>;
  onWakeFromSleep?(listener: () => void): () => void;
  clearAccountSession?(accountKey: string): Promise<{ ok: boolean }>;
  confirmExternalUrl?(token: string): Promise<{ ok: boolean; error?: string }>;
  openUpdateRelease?(url: string): Promise<void>;
  downloadAndInstallUpdate?(opts: DesktopUpdateDownloadOptions): Promise<DesktopUpdateDownloadResult>;
  setZoomFactor?(factor: number): number;
  onDesktopEvent(listener: (event: DesktopEvent) => void): () => void;
}

declare global {
  interface Window {
    tiebaDesktop?: TiebaDesktopBridge;
  }
}

const bridge = (): TiebaDesktopBridge | undefined =>
  typeof window === 'undefined' ? undefined : window.tiebaDesktop;

/** 布局类调用失败不应打断界面，只留一条控制台记录。 */
function fireAndForget(task: Promise<unknown> | undefined): void {
  task?.catch((error: unknown) => console.warn('[桌面桥接]', error));
}

let lastLayout = '';

export const desktop = {
  get available(): boolean {
    return bridge() !== undefined;
  },
  get platform(): string {
    return bridge()?.platform ?? 'web';
  },

  async connection(): Promise<DesktopServerConnection | null> {
    return (await bridge()?.getServerConnection()) ?? null;
  },

  async openWebTab(options: OpenWebTabOptions): Promise<DesktopWebTab | null> {
    return (await bridge()?.openWebTab(options)) ?? null;
  },
  closeWebTab(tabId: string): void {
    fireAndForget(bridge()?.closeWebTab(tabId));
  },
  navigate(tabId: string, action: WebTabAction): void {
    fireAndForget(bridge()?.navigateWebTab(tabId, action));
  },

  syncViewport(layout: DesktopLayout): void {
    const key = JSON.stringify(layout);
    if (key === lastLayout) return;
    lastLayout = key;
    fireAndForget(bridge()?.updateViewportLayout(layout));
  },
  setModal(sourceId: string, active: boolean): void {
    fireAndForget(bridge()?.setModalOverlayActive(active, sourceId));
  },

  async openLogin(role: AccountRole, label?: string): Promise<DesktopWebTab | null> {
    return (await bridge()?.openAccountLoginWindow(role, label)) ?? null;
  },
  async capture(tabId: string, fullPage: boolean): Promise<DesktopScreenshot | null> {
    return (await bridge()?.captureTabScreenshot(tabId, { fullPage })) ?? null;
  },
  async summary(tabId: string, maxChars = 4000) {
    return (await bridge()?.getTabReadOnlySummary(tabId, maxChars)) ?? null;
  },
  async notify(title: string, body: string, deepLink: Record<string, unknown> | null, sound: boolean) {
    return (await bridge()?.showNativeNotification({ title, body, deepLink, sound }))?.shown ?? false;
  },
  async clearAccountSession(accountKey: string): Promise<{ ok: boolean }> {
    return (await bridge()?.clearAccountSession?.(accountKey)) ?? { ok: true };
  },
  async getDesktopPrefs(): Promise<DesktopPreferences | null> {
    return (await bridge()?.getDesktopPrefs?.()) ?? null;
  },
  async updateDesktopPrefs(patch: Partial<DesktopPreferences>): Promise<DesktopPreferences | null> {
    return (await bridge()?.updateDesktopPrefs?.(patch)) ?? null;
  },
  async exportDiagnostics(): Promise<DiagnosticExportResult> {
    return (
      (await bridge()?.exportDiagnostics?.()) ?? {
        ok: false,
        message: '当前环境不支持导出诊断信息',
      }
    );
  },
  async openInstallDir(): Promise<DesktopActionResult> {
    return (await bridge()?.openInstallDir?.()) ?? { ok: false, error: '当前环境不支持打开安装目录' };
  },
  async openAvFaq(): Promise<DesktopActionResult> {
    return (await bridge()?.openAvFaq?.()) ?? { ok: false, error: '当前环境不支持打开排查说明' };
  },
  async retryCoreStart(): Promise<DesktopActionResult> {
    return (await bridge()?.retryCoreStart?.()) ?? { ok: false, error: '当前环境不支持重试启动' };
  },
  async updateTraySignSummary(summary: TraySignSummary | null): Promise<{ ok: boolean }> {
    return (await bridge()?.updateTraySignSummary?.(summary)) ?? { ok: false };
  },
  onWakeFromSleep(listener: () => void): () => void {
    return bridge()?.onWakeFromSleep?.(listener) ?? (() => {});
  },
  async confirmExternalUrl(token: string): Promise<{ ok: boolean; error?: string }> {
    return (await bridge()?.confirmExternalUrl?.(token)) ?? { ok: false, error: '当前环境不支持打开外部链接确认' };
  },
  async openUpdateRelease(url: string): Promise<void> {
    const fn = bridge()?.openUpdateRelease;
    if (typeof fn === 'function') {
      await fn(url);
      return;
    }
    if (typeof window !== 'undefined') {
      window.open(url, '_blank', 'noopener,noreferrer');
    }
  },
  async downloadAndInstallUpdate(opts: DesktopUpdateDownloadOptions): Promise<DesktopUpdateDownloadResult> {
    const fn = bridge()?.downloadAndInstallUpdate;
    if (typeof fn !== 'function') {
      return { ok: false, error: '当前环境不支持应用内下载更新' };
    }
    return await fn(opts);
  },
  setZoomFactor(factor: number): boolean {
    const fn = bridge()?.setZoomFactor;
    if (typeof fn !== 'function') return false;
    const clamped = Number.isFinite(factor) ? Math.min(1.5, Math.max(0.75, factor)) : 1;
    fn(clamped);
    return true;
  },
  onEvent(listener: (event: DesktopEvent) => void): () => void {
    return bridge()?.onDesktopEvent(listener) ?? (() => {});
  },
};

/** 每个贴吧账号对应一个互相隔离的网页登录空间。 */
export function webSpaceOf(account: Pick<Account, 'id'> | null | undefined): string {
  return account?.id ?? 'default';
}
