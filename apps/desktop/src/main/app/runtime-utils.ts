import fs from 'node:fs';
import path from 'node:path';
import { app, type BrowserWindow, type WebContentsView } from 'electron';
import { isSafeHttpUrl } from '../../shared/tieba-url';
import type { ElectronViewBinder } from '../browser-tabs';
import type {
  ManagedViewportView,
  ViewHostAdapter,
  WindowSize,
} from '../viewport-coordinator';

export class ElectronViewHost implements ViewHostAdapter, ElectronViewBinder {
  private readonly views = new Map<string, WebContentsView>();

  constructor(private readonly mainWindow: BrowserWindow) {}

  bind(id: string, view: WebContentsView): void {
    this.views.set(id, view);
  }

  unbind(id: string): void {
    this.views.delete(id);
  }

  attach(managed: ManagedViewportView): void {
    const view = this.views.get(managed.id);
    if (!view || this.mainWindow.isDestroyed()) return;
    try {
      this.mainWindow.contentView.addChildView(view);
    } catch {
      // Ignore if view is already attached or window is closing.
    }
  }

  detach(managed: ManagedViewportView): void {
    const view = this.views.get(managed.id);
    if (!view || this.mainWindow.isDestroyed()) return;
    try {
      this.mainWindow.contentView.removeChildView(view);
    } catch {
      // Ignore if view was already detached or window is closing.
    }
  }

  getWindowSize(): WindowSize {
    if (this.mainWindow.isDestroyed()) return { width: 0, height: 0 };
    const [width, height] = this.mainWindow.getContentSize();
    return { width, height };
  }
}

export function resolveCoreBinaryPathForScheduler(
  baseDir: string,
  resourcesPath?: string,
): string {
  const binName = process.platform === 'win32' ? 'tieba-prime.exe' : 'tieba-prime';
  const candidates = [
    process.env.TIEBA_PRIME_SERVER_BIN?.trim() ?? '',
    resourcesPath ? path.join(resourcesPath, 'bin', binName) : '',
    path.resolve(baseDir, '../../resources/bin', binName),
    path.resolve(baseDir, '../../../../target/release', binName),
    path.resolve(baseDir, '../../../../target/debug', binName),
  ].filter(Boolean);
  for (const candidate of candidates) {
    if (fs.existsSync(candidate)) {
      return candidate;
    }
  }
  return resourcesPath
    ? path.join(resourcesPath, 'bin', binName)
    : path.resolve(baseDir, '../../resources/bin', binName);
}

const ALLOWED_DEV_UI_HOSTS = new Set<string>(['127.0.0.1', 'localhost', '::1', '[::1]']);

export function resolveAllowedDevUiUrl(isPackaged: boolean, raw?: string): string | null {
  if (isPackaged) {
    return null;
  }
  const trimmed = raw?.trim();
  if (!trimmed || !isSafeHttpUrl(trimmed)) {
    return null;
  }
  try {
    const parsed = new URL(trimmed);
    if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') {
      return null;
    }
    if (parsed.username || parsed.password) {
      return null;
    }
    const host = parsed.hostname.toLowerCase();
    if (!ALLOWED_DEV_UI_HOSTS.has(host)) {
      return null;
    }
    return parsed.toString();
  } catch {
    return null;
  }
}

export function isDevMode(): boolean {
  if (app.isPackaged) {
    return false;
  }
  return (
    process.env.NODE_ENV === 'development' ||
    Boolean(resolveAllowedDevUiUrl(app.isPackaged, process.env.TIEBA_PRIME_DEV_UI_URL))
  );
}

export async function resolveFallbackWebFile(baseDir: string): Promise<string | null> {
  const candidates = [
    path.join(process.resourcesPath, 'web', 'index.html'),
    path.resolve(baseDir, '../../resources/web/index.html'),
    path.resolve(baseDir, '../../../web/dist/index.html'),
  ];
  for (const file of candidates) {
    if (fs.existsSync(file)) {
      return file;
    }
  }
  return null;
}

export async function serverServesHtml(baseUrl: string): Promise<boolean> {
  try {
    const controller = new AbortController();
    const timer = setTimeout(() => controller.abort(), 1_500);
    try {
      const response = await fetch(`${baseUrl}/`, {
        method: 'GET',
        signal: controller.signal,
      });
      const contentType = response.headers.get('content-type') ?? '';
      if (!response.ok || !contentType.includes('text/html')) {
        return false;
      }
      const html = await response.text();
      // Reject crates/server/fallback_static/index.html so packaged resources/web is used instead.
      const isFallbackPage = html.includes('当前未检测到已构建的前端页面资源');
      const hasSpaRoot = html.includes('id="app"') || html.includes("id='app'");
      const hasScript = /<script\b/i.test(html);
      return !isFallbackPage && hasSpaRoot && hasScript;
    } finally {
      clearTimeout(timer);
    }
  } catch {
    return false;
  }
}

export function normalizeFileUrl(raw: string): string | null {
  try {
    const parsed = new URL(raw);
    if (parsed.protocol !== 'file:') return null;
    parsed.search = '';
    parsed.hash = '';
    return parsed.toString();
  } catch {
    return null;
  }
}
