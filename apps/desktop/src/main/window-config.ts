import fs from 'node:fs';
import path from 'node:path';
import type { Session } from 'electron';
import type { CoreLifecycleStatus } from '../shared/types';

export const APP_DISPLAY_NAME = '贴吧 Prime';
export const APP_USER_MODEL_ID = 'com.tieba-prime.desktop';

export interface MainWindowWebPreferencesConfig {
  preload: string;
  contextIsolation: true;
  nodeIntegration: false;
  nodeIntegrationInSubFrames: false;
  nodeIntegrationInWorker: false;
  sandbox: true;
  webSecurity: true;
  allowRunningInsecureContent: false;
  webviewTag: false;
  navigateOnDragDrop: false;
  safeDialogs: true;
}

export interface MainWindowOptionsConfig {
  width: number;
  height: number;
  minWidth: number;
  minHeight: number;
  title: string;
  show: boolean;
  autoHideMenuBar: boolean;
  backgroundColor: string;
  icon?: string;
  webPreferences: MainWindowWebPreferencesConfig;
}

export interface BuildMainWindowOptionsInput {
  platform: NodeJS.Platform;
  preloadPath: string;
  iconPath?: string;
  title?: string;
  backgroundColor?: string;
}

export function shouldHideMenuBar(platform: NodeJS.Platform): boolean {
  return platform !== 'darwin';
}

export function buildMainWindowOptions(
  input: BuildMainWindowOptionsInput,
): MainWindowOptionsConfig {
  const options: MainWindowOptionsConfig = {
    width: 1360,
    height: 880,
    minWidth: 960,
    minHeight: 640,
    title: input.title ?? APP_DISPLAY_NAME,
    show: false,
    autoHideMenuBar: shouldHideMenuBar(input.platform),
    backgroundColor: input.backgroundColor ?? '#f8fafc',
    webPreferences: {
      preload: input.preloadPath,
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
    },
  };

  if (input.iconPath && input.iconPath.trim()) {
    options.icon = input.iconPath;
  }

  return options;
}

export function resolveFirstExistingPath(
  candidates: readonly string[],
  existsSync: (filePath: string) => boolean = fs.existsSync,
): string | undefined {
  for (const candidate of candidates) {
    const trimmed = candidate.trim();
    if (!trimmed) continue;
    try {
      if (existsSync(trimmed)) {
        return trimmed;
      }
    } catch {
      // Ignore unreadable candidate path and continue fallback chain.
    }
  }
  return undefined;
}

export function resolveAppIconPath(
  resourcesPath?: string,
  baseDir: string = __dirname,
  platform: NodeJS.Platform = process.platform,
  existsSync: (filePath: string) => boolean = fs.existsSync,
): string | undefined {
  const preferredFile = platform === 'win32' ? 'icon.ico' : 'icon.png';
  const candidates = [
    resourcesPath ? path.join(resourcesPath, 'icons', preferredFile) : '',
    resourcesPath ? path.join(resourcesPath, 'icons', 'icon.png') : '',
    resourcesPath ? path.join(resourcesPath, preferredFile) : '',
    resourcesPath ? path.join(resourcesPath, 'icon.png') : '',
    path.resolve(baseDir, '../../resources/icons', preferredFile),
    path.resolve(baseDir, '../../resources/icons/icon.png'),
  ];
  return resolveFirstExistingPath(candidates, existsSync);
}

export function resolveTrayIconPath(
  resourcesPath?: string,
  baseDir: string = __dirname,
  existsSync: (filePath: string) => boolean = fs.existsSync,
): string | undefined {
  const candidates = [
    resourcesPath ? path.join(resourcesPath, 'icons', 'tray.png') : '',
    resourcesPath ? path.join(resourcesPath, 'icons', 'icon.png') : '',
    resourcesPath ? path.join(resourcesPath, 'tray-icon.png') : '',
    resourcesPath ? path.join(resourcesPath, 'icon.png') : '',
    path.resolve(baseDir, '../../resources/icons/tray.png'),
    path.resolve(baseDir, '../../resources/icons/icon.png'),
  ];
  return resolveFirstExistingPath(candidates, existsSync);
}

export function shouldResetAllowedAppOrigin(status: CoreLifecycleStatus): boolean {
  return status === 'stopped' || status === 'error' || status === 'restarting';
}

const hardenedDefaultSessions = new WeakSet<object>();

export function hardenDefaultSession(defaultSession: Session): void {
  if (typeof defaultSession.setPermissionRequestHandler === 'function') {
    defaultSession.setPermissionRequestHandler((_wc, _permission, callback) => {
      callback(false);
    });
  }
  if (typeof defaultSession.setPermissionCheckHandler === 'function') {
    defaultSession.setPermissionCheckHandler(() => false);
  }
  if (typeof defaultSession.setDevicePermissionHandler === 'function') {
    defaultSession.setDevicePermissionHandler(() => false);
  }
  if (typeof defaultSession.setDisplayMediaRequestHandler === 'function') {
    defaultSession.setDisplayMediaRequestHandler((_request, callback) => {
      callback({});
    });
  }
  if (typeof defaultSession.setBluetoothPairingHandler === 'function') {
    defaultSession.setBluetoothPairingHandler((_details, callback) => {
      callback({ confirmed: false });
    });
  }
  if (!hardenedDefaultSessions.has(defaultSession)) {
    hardenedDefaultSessions.add(defaultSession);
    if (typeof defaultSession.on === 'function') {
      defaultSession.on('will-download', (event, item) => {
        event.preventDefault();
        item.cancel();
      });
    }
  }
}

export function handleMainCertificateError(
  event: { preventDefault(): void },
  callback: (isTrusted: boolean) => void,
  devMode: boolean,
): void {
  if (!devMode) {
    event.preventDefault();
    callback(false);
  }
}
