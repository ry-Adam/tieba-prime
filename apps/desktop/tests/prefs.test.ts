import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { describe, it } from 'node:test';
import {
  DEFAULT_DESKTOP_PREFS,
  DESKTOP_PREFS_FILENAME,
  DesktopPrefsStore,
  applyLoginItemSettings,
  getDesktopPrefsPath,
  loadDesktopPrefs,
  normalizeDesktopPrefs,
  saveDesktopPrefs,
  shouldStartMinimized,
  type LoginItemSettingsInput,
} from '../src/main/prefs';

function createTempDir(): string {
  return fs.mkdtempSync(path.join(os.tmpdir(), 'tieba-prime-prefs-'));
}

describe('desktop-prefs persistence', () => {
  it('returns default preferences when file is missing', () => {
    const dir = createTempDir();
    try {
      const prefs = loadDesktopPrefs(dir);
      assert.deepEqual(prefs, DEFAULT_DESKTOP_PREFS);
      assert.equal(prefs.autoStart, false);
      assert.equal(prefs.startMinimizedToTray, true);
      assert.equal(prefs.closeToTray, true);
      assert.equal(prefs.scheduledWakeupEnabled, false);
      assert.equal(prefs.scheduledWakeupIntervalMinutes, 15);
    } finally {
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });

  it('saves atomically and loads back exact boolean and scheduler preferences', () => {
    const dir = createTempDir();
    try {
      const saved = saveDesktopPrefs(dir, {
        autoStart: true,
        startMinimizedToTray: false,
        closeToTray: false,
        scheduledWakeupEnabled: true,
        scheduledWakeupIntervalMinutes: 30,
      });
      assert.deepEqual(saved, {
        autoStart: true,
        startMinimizedToTray: false,
        closeToTray: false,
        scheduledWakeupEnabled: true,
        scheduledWakeupIntervalMinutes: 30,
      });
      const filePath = getDesktopPrefsPath(dir);
      assert.equal(path.basename(filePath), DESKTOP_PREFS_FILENAME);
      assert.equal(fs.existsSync(filePath), true);

      // No leftover temporary atomic-write files.
      const files = fs.readdirSync(dir);
      assert.deepEqual(files, [DESKTOP_PREFS_FILENAME]);

      const loaded = loadDesktopPrefs(dir);
      assert.deepEqual(loaded, saved);
    } finally {
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });

  it('falls back to defaults on corrupt JSON or invalid field types', () => {
    const dir = createTempDir();
    try {
      const filePath = getDesktopPrefsPath(dir);
      fs.writeFileSync(filePath, '{corrupt json!!!', 'utf8');
      assert.deepEqual(loadDesktopPrefs(dir), DEFAULT_DESKTOP_PREFS);

      fs.writeFileSync(
        filePath,
        JSON.stringify({
          autoStart: 'yes',
          startMinimizedToTray: 123,
          closeToTray: false,
        }),
        'utf8',
      );
      assert.deepEqual(loadDesktopPrefs(dir), {
        autoStart: false,
        startMinimizedToTray: true,
        closeToTray: false,
        scheduledWakeupEnabled: false,
        scheduledWakeupIntervalMinutes: 15,
      });

      assert.deepEqual(normalizeDesktopPrefs(null), DEFAULT_DESKTOP_PREFS);
      assert.deepEqual(normalizeDesktopPrefs([]), DEFAULT_DESKTOP_PREFS);
    } finally {
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });

  it('honors --minimized flag only when startMinimizedToTray is enabled', () => {
    assert.equal(
      shouldStartMinimized(['app', '--minimized'], {
        autoStart: true,
        startMinimizedToTray: true,
        closeToTray: true,
        scheduledWakeupEnabled: false,
        scheduledWakeupIntervalMinutes: 15,
      }),
      true,
    );
    assert.equal(
      shouldStartMinimized(['app', '--minimized'], {
        autoStart: true,
        startMinimizedToTray: false,
        closeToTray: true,
        scheduledWakeupEnabled: false,
        scheduledWakeupIntervalMinutes: 15,
      }),
      false,
    );
    assert.equal(
      shouldStartMinimized(['app'], {
        autoStart: true,
        startMinimizedToTray: true,
        closeToTray: true,
        scheduledWakeupEnabled: false,
        scheduledWakeupIntervalMinutes: 15,
      }),
      false,
    );
  });

  it('guards applyLoginItemSettings on Linux and headless/throwing hosts', () => {
    const calls: LoginItemSettingsInput[] = [];
    const fakeApp = {
      setLoginItemSettings(settings: LoginItemSettingsInput) {
        calls.push(settings);
      },
    };

    // Linux must safely skip without throwing or calling setLoginItemSettings.
    assert.equal(
      applyLoginItemSettings(fakeApp, { ...DEFAULT_DESKTOP_PREFS, autoStart: true }, 'linux'),
      false,
    );
    assert.equal(calls.length, 0);

    // Windows passes --minimized when startMinimizedToTray is true.
    assert.equal(
      applyLoginItemSettings(
        fakeApp,
        {
          ...DEFAULT_DESKTOP_PREFS,
          autoStart: true,
          startMinimizedToTray: true,
          closeToTray: true,
        },
        'win32',
      ),
      true,
    );
    assert.deepEqual(calls.at(-1), { openAtLogin: true, args: ['--minimized'] });

    // macOS omits --minimized when startMinimizedToTray is false.
    assert.equal(
      applyLoginItemSettings(
        fakeApp,
        {
          ...DEFAULT_DESKTOP_PREFS,
          autoStart: false,
          startMinimizedToTray: false,
          closeToTray: true,
        },
        'darwin',
      ),
      true,
    );
    assert.deepEqual(calls.at(-1), { openAtLogin: false, args: [] });

    // Throwing implementation never escapes.
    assert.equal(
      applyLoginItemSettings(
        {
          setLoginItemSettings() {
            throw new Error('unsupported');
          },
        },
        DEFAULT_DESKTOP_PREFS,
        'win32',
      ),
      false,
    );
  });

  it('updates DesktopPrefsStore, persists, invokes login items, and notifies listeners', () => {
    const dir = createTempDir();
    try {
      const loginCalls: LoginItemSettingsInput[] = [];
      const store = new DesktopPrefsStore({
        userDataDir: dir,
        platform: 'win32',
        loginItemApp: {
          setLoginItemSettings(settings) {
            loginCalls.push(settings);
          },
        },
      });
      const events: boolean[] = [];
      const off = store.onChange((prefs) => events.push(prefs.autoStart));

      const next = store.update({ autoStart: true });
      assert.equal(next.autoStart, true);
      assert.equal(next.closeToTray, true);
      assert.deepEqual(events, [true]);
      assert.deepEqual(loginCalls, [{ openAtLogin: true, args: ['--minimized'] }]);
      assert.deepEqual(loadDesktopPrefs(dir), next);

      off();
      store.update({ closeToTray: false });
      assert.deepEqual(events, [true]);
      assert.equal(loadDesktopPrefs(dir).closeToTray, false);
    } finally {
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });
});

describe('sandboxed preload bundle guard', () => {
  it('dist/preload/index.js only calls require("electron") at runtime', () => {
    const preloadBundlePath = path.resolve(__dirname, '../../dist/preload/index.js');
    assert.equal(
      fs.existsSync(preloadBundlePath),
      true,
      `Expected built preload bundle at ${preloadBundlePath}`,
    );
    const source = fs.readFileSync(preloadBundlePath, 'utf8');
    const requires = [...source.matchAll(/require\(([^)]+)\)/g)].map((m) => m[1].trim());
    assert.ok(requires.length > 0, 'Expected preload bundle to require("electron")');
    for (const req of requires) {
      assert.equal(
        req === '"electron"' || req === "'electron'",
        true,
        `Unexpected runtime require(${req}) in sandboxed preload bundle`,
      );
    }
  });
});
