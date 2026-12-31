import fs from 'node:fs';
import path from 'node:path';
import type { DesktopPreferences } from '../shared/types';
import {
  DEFAULT_WAKEUP_INTERVAL_MINUTES,
  normalizeWakeupIntervalMinutes,
} from './os-scheduler';

export const DESKTOP_PREFS_FILENAME = 'desktop-prefs.json';

export const DEFAULT_DESKTOP_PREFS: Readonly<DesktopPreferences> = Object.freeze({
  autoStart: false,
  startMinimizedToTray: true,
  closeToTray: true,
  scheduledWakeupEnabled: false,
  scheduledWakeupIntervalMinutes: DEFAULT_WAKEUP_INTERVAL_MINUTES,
});

export interface LoginItemSettingsInput {
  openAtLogin: boolean;
  args?: string[];
}

export interface LoginItemAppLike {
  setLoginItemSettings?: (settings: LoginItemSettingsInput) => void;
}

function isPlainObject(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

export function getDesktopPrefsPath(userDataDir: string): string {
  return path.join(userDataDir, DESKTOP_PREFS_FILENAME);
}

export function normalizeDesktopPrefs(
  raw: unknown,
  fallback: DesktopPreferences = DEFAULT_DESKTOP_PREFS,
): DesktopPreferences {
  const base: DesktopPreferences = {
    autoStart: Boolean(fallback.autoStart),
    startMinimizedToTray: Boolean(fallback.startMinimizedToTray),
    closeToTray: Boolean(fallback.closeToTray),
    scheduledWakeupEnabled: Boolean(fallback.scheduledWakeupEnabled),
    scheduledWakeupIntervalMinutes: normalizeWakeupIntervalMinutes(
      fallback.scheduledWakeupIntervalMinutes,
      DEFAULT_WAKEUP_INTERVAL_MINUTES,
    ),
  };
  if (!isPlainObject(raw)) {
    return base;
  }
  return {
    autoStart: typeof raw.autoStart === 'boolean' ? raw.autoStart : base.autoStart,
    startMinimizedToTray:
      typeof raw.startMinimizedToTray === 'boolean'
        ? raw.startMinimizedToTray
        : base.startMinimizedToTray,
    closeToTray: typeof raw.closeToTray === 'boolean' ? raw.closeToTray : base.closeToTray,
    scheduledWakeupEnabled:
      typeof raw.scheduledWakeupEnabled === 'boolean'
        ? raw.scheduledWakeupEnabled
        : base.scheduledWakeupEnabled,
    scheduledWakeupIntervalMinutes:
      typeof raw.scheduledWakeupIntervalMinutes === 'number'
        ? normalizeWakeupIntervalMinutes(
            raw.scheduledWakeupIntervalMinutes,
            base.scheduledWakeupIntervalMinutes,
          )
        : base.scheduledWakeupIntervalMinutes,
  };
}

export function loadDesktopPrefs(userDataDir: string): DesktopPreferences {
  const filePath = getDesktopPrefsPath(userDataDir);
  try {
    const rawText = fs.readFileSync(filePath, 'utf8');
    const parsed: unknown = JSON.parse(rawText);
    return normalizeDesktopPrefs(parsed, DEFAULT_DESKTOP_PREFS);
  } catch {
    return { ...DEFAULT_DESKTOP_PREFS };
  }
}

export function saveDesktopPrefs(
  userDataDir: string,
  prefs: DesktopPreferences,
): DesktopPreferences {
  const normalized = normalizeDesktopPrefs(prefs, DEFAULT_DESKTOP_PREFS);
  const filePath = getDesktopPrefsPath(userDataDir);
  fs.mkdirSync(userDataDir, { recursive: true });
  const tmpPath = `${filePath}.${process.pid}.${Date.now()}.tmp`;
  const content = `${JSON.stringify(normalized, null, 2)}\n`;
  try {
    fs.writeFileSync(tmpPath, content, 'utf8');
    fs.renameSync(tmpPath, filePath);
  } catch (error) {
    try {
      if (fs.existsSync(tmpPath)) {
        fs.unlinkSync(tmpPath);
      }
    } catch {
      // Ignore cleanup failure for temp file.
    }
    throw error;
  }
  return normalized;
}

export function shouldStartMinimized(
  argv: readonly string[],
  prefs: DesktopPreferences,
): boolean {
  return argv.includes('--minimized') && prefs.startMinimizedToTray;
}

export function applyLoginItemSettings(
  appLike: LoginItemAppLike | null | undefined,
  prefs: DesktopPreferences,
  platform: NodeJS.Platform = process.platform,
): boolean {
  // Electron's setLoginItemSettings is only officially supported on Windows and macOS.
  if (platform !== 'win32' && platform !== 'darwin') {
    return false;
  }
  if (!appLike || typeof appLike.setLoginItemSettings !== 'function') {
    return false;
  }
  try {
    appLike.setLoginItemSettings({
      openAtLogin: prefs.autoStart,
      args: prefs.startMinimizedToTray ? ['--minimized'] : [],
    });
    return true;
  } catch {
    return false;
  }
}

export interface DesktopPrefsStoreOptions {
  userDataDir: string;
  loginItemApp?: LoginItemAppLike | null;
  platform?: NodeJS.Platform;
  onChange?: (prefs: DesktopPreferences) => void;
}

export class DesktopPrefsStore {
  private readonly userDataDir: string;
  private readonly loginItemApp: LoginItemAppLike | null | undefined;
  private readonly platform: NodeJS.Platform;
  private readonly listeners = new Set<(prefs: DesktopPreferences) => void>();
  private current: DesktopPreferences;

  constructor(options: DesktopPrefsStoreOptions) {
    this.userDataDir = options.userDataDir;
    this.loginItemApp = options.loginItemApp;
    this.platform = options.platform ?? process.platform;
    this.current = loadDesktopPrefs(this.userDataDir);
    if (options.onChange) {
      this.listeners.add(options.onChange);
    }
  }

  get(): DesktopPreferences {
    return { ...this.current };
  }

  update(patch: Partial<DesktopPreferences>): DesktopPreferences {
    const next = normalizeDesktopPrefs(patch, this.current);
    const saved = saveDesktopPrefs(this.userDataDir, next);
    this.current = saved;
    this.applyCurrentLoginItemSettings();
    for (const listener of this.listeners) {
      listener(this.get());
    }
    return this.get();
  }

  applyCurrentLoginItemSettings(): boolean {
    return applyLoginItemSettings(this.loginItemApp, this.current, this.platform);
  }

  onChange(listener: (prefs: DesktopPreferences) => void): () => void {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  }
}
