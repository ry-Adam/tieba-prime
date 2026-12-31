import { Menu, type BrowserWindow } from 'electron';
import { isSafeHttpUrl } from '../../shared/tieba-url';
import type { DesktopEvent } from '../../shared/types';
import { buildMainWindowContextMenuTemplate } from './menus';
import { handleMainCertificateError } from '../window-config';

export function wireMainWindowSecurityGuards(params: {
  win: BrowserWindow;
  devMode: boolean;
  isNavigationAllowed: (url: string) => boolean;
  onExternalUrl: (url: string) => void;
}): void {
  const { win, devMode, isNavigationAllowed, onExternalUrl } = params;

  // Prevent arbitrary top-level navigation and redirects away from the main shell.
  const guardMainNavigation = (event: Electron.Event, url: string) => {
    if (isNavigationAllowed(url)) {
      return;
    }
    event.preventDefault();
    if (isSafeHttpUrl(url)) {
      onExternalUrl(url);
    }
  };
  win.webContents.on('will-navigate', guardMainNavigation);
  win.webContents.on('will-redirect', guardMainNavigation);
  win.webContents.on('will-attach-webview', (event) => {
    event.preventDefault();
  });
  win.webContents.on('will-frame-navigate', (details) => {
    const targetUrl = details.url;
    if (targetUrl === 'about:blank' || isNavigationAllowed(targetUrl)) {
      return;
    }
    details.preventDefault();
    if (details.isMainFrame && isSafeHttpUrl(targetUrl)) {
      onExternalUrl(targetUrl);
    }
  });
  win.webContents.on('certificate-error', (event, _url, _error, _certificate, callback) => {
    handleMainCertificateError(event, callback, devMode);
  });
  win.webContents.on('context-menu', (_event, params) => {
    if (win.isDestroyed()) return;
    const template = buildMainWindowContextMenuTemplate(win, params, devMode);
    Menu.buildFromTemplate(template).popup({ window: win });
  });
  win.webContents.setWindowOpenHandler(({ url }) => {
    if (isSafeHttpUrl(url)) {
      onExternalUrl(url);
    }
    return { action: 'deny' };
  });
}

export function attachDesktopWindowEvents(params: {
  win: BrowserWindow;
  startMinimized: boolean;
  onResize: () => void;
  onRefreshTray: () => void;
  onClose: (event: Electron.Event) => void;
  onClosed: () => void;
}): void {
  const { win, startMinimized, onResize, onRefreshTray, onClose, onClosed } = params;
  win.once('ready-to-show', () => {
    if (win.isDestroyed()) return;
    if (!startMinimized) {
      win.show();
    }
    onRefreshTray();
  });
  win.on('resize', onResize);
  win.on('maximize', onResize);
  win.on('unmaximize', onResize);
  win.on('show', onRefreshTray);
  win.on('hide', onRefreshTray);
  win.on('minimize', onRefreshTray);
  win.on('restore', onRefreshTray);
  win.on('close', onClose);
  win.on('closed', onClosed);
}

export function emitEventToMainWindow(
  win: BrowserWindow | null,
  channel: string,
  event: DesktopEvent,
): void {
  if (!win || win.isDestroyed() || win.webContents.isDestroyed()) {
    return;
  }
  win.webContents.send(channel, event);
}
