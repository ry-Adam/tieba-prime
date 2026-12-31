import { execFile } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import type { ScheduledWakeupMechanism } from '../../shared/types';
import {
  DEFAULT_WAKEUP_INTERVAL_MINUTES,
  EPHEMERAL_UNSUPPORTED_MESSAGE,
  LAUNCHD_LABEL,
  MAX_WAKEUP_INTERVAL_MINUTES,
  MIN_WAKEUP_INTERVAL_MINUTES,
  SYSTEMD_TIMER_UNIT,
  WINDOWS_TASK_NAME,
  type OsSchedulerOptions,
  type ScheduledWakeupCapability,
  type SchedulerExecResult,
  type SchedulerFsAdapter,
} from './types';

export function normalizeWakeupIntervalMinutes(
  value: unknown,
  fallback: number = DEFAULT_WAKEUP_INTERVAL_MINUTES,
): number {
  const safeFallback =
    typeof fallback === 'number' && Number.isFinite(fallback)
      ? Math.min(
          MAX_WAKEUP_INTERVAL_MINUTES,
          Math.max(MIN_WAKEUP_INTERVAL_MINUTES, Math.round(fallback)),
        )
      : DEFAULT_WAKEUP_INTERVAL_MINUTES;
  if (typeof value !== 'number' || !Number.isFinite(value)) {
    return safeFallback;
  }
  return Math.min(
    MAX_WAKEUP_INTERVAL_MINUTES,
    Math.max(MIN_WAKEUP_INTERVAL_MINUTES, Math.round(value)),
  );
}

export function assertSafeSchedulerPath(value: string, label: string): string {
  if (typeof value !== 'string') {
    throw new Error(`${label}格式无效`);
  }
  const trimmed = value.trim();
  if (!trimmed) {
    throw new Error(`${label}不能为空`);
  }
  if (/[\0\r\n]/.test(trimmed)) {
    throw new Error(`${label}包含不允许的控制字符`);
  }
  return trimmed;
}

/**
 * Detects ephemeral/portable runtime paths or env flags whose binaries vanish after exit.
 */
export function isEphemeralRuntimePath(
  filePath: string,
  env: NodeJS.ProcessEnv = process.env,
): boolean {
  if (
    env.APPIMAGE?.trim() ||
    env.PORTABLE_EXECUTABLE_FILE?.trim() ||
    env.PORTABLE_EXECUTABLE_DIR?.trim()
  ) {
    return true;
  }
  const raw = (filePath ?? '').trim();
  if (!raw) return false;
  const posix = raw.replace(/\\/g, '/');

  // Linux AppImage mount directory
  if (/^\/tmp\/\.mount_/i.test(posix) || /\/tmp\/\.mount_/i.test(posix)) {
    return true;
  }
  // Windows Portable temp extraction paths
  if (
    /\/Temp\//i.test(posix) ||
    /\\Temp\\/i.test(raw) ||
    /(?:^|\/)ns[^/]*\.tmp(?:\/|$)/i.test(posix)
  ) {
    return true;
  }
  // macOS DMG mount or AppTranslocation sandbox path
  if (posix.startsWith('/Volumes/') || posix.includes('/AppTranslocation/')) {
    return true;
  }
  return false;
}

/**
 * Detects test/fixture modes where persistent OS timers must never be registered (R3-02).
 */
export function isTestOrFixtureSchedulerMode(
  env: NodeJS.ProcessEnv = process.env,
  argv: readonly string[] = process.argv,
): boolean {
  if (argv.some((arg) => arg === '--fixture-mode')) {
    return true;
  }
  if (
    env.TIEBA_PRIME_FIXTURE_MODE === '1' ||
    env.TIEBA_PRIME_TEST_GUARD === '1' ||
    env.TIEBA_PRIME_TEST_MODE === '1'
  ) {
    return true;
  }
  return false;
}

export function getMechanismForPlatform(
  platform: NodeJS.Platform,
): ScheduledWakeupMechanism {
  switch (platform) {
    case 'linux':
      return 'systemd-user';
    case 'win32':
      return 'schtasks';
    case 'darwin':
      return 'launchd';
    default:
      return 'unsupported';
  }
}

export function getTaskNameForPlatform(platform: NodeJS.Platform): string {
  switch (platform) {
    case 'linux':
      return SYSTEMD_TIMER_UNIT;
    case 'win32':
      return WINDOWS_TASK_NAME;
    case 'darwin':
      return LAUNCHD_LABEL;
    default:
      return '';
  }
}

/**
 * Resolves the bundled core binary path correctly across Linux, Windows, and macOS.
 */
export function resolveDefaultBinaryPath(
  platform: NodeJS.Platform,
  options: Pick<OsSchedulerOptions, 'resourcesPath' | 'execPath'> = {},
): string {
  const binName = platform === 'win32' ? 'tieba-prime.exe' : 'tieba-prime';
  const resourcesPath =
    options.resourcesPath?.trim() ||
    (process as NodeJS.Process & { resourcesPath?: string }).resourcesPath?.trim();
  if (resourcesPath) {
    return platform === 'win32'
      ? path.win32.join(resourcesPath, 'bin', binName)
      : path.posix.join(resourcesPath.replace(/\\/g, '/'), 'bin', binName);
  }
  const execPath = options.execPath ?? process.execPath;
  if (platform === 'darwin') {
    const posixExec = execPath.replace(/\\/g, '/');
    if (posixExec.includes('/Contents/MacOS/')) {
      return path.posix.resolve(path.posix.dirname(posixExec), '../Resources/bin', binName);
    }
    return path.posix.join(path.posix.dirname(posixExec), 'Resources', 'bin', binName);
  }
  if (platform === 'win32') {
    return path.win32.join(path.win32.dirname(execPath), 'resources', 'bin', binName);
  }
  return path.posix.join(path.posix.dirname(execPath.replace(/\\/g, '/')), 'resources', 'bin', binName);
}

export function getScheduledWakeupCapability(
  options: OsSchedulerOptions = {},
): ScheduledWakeupCapability {
  const platform = options.platform ?? process.platform;
  const env = options.env ?? process.env;
  const argv = options.argv ?? process.argv;
  const mechanism = getMechanismForPlatform(platform);

  if (mechanism === 'unsupported') {
    return {
      supported: false,
      hidden: false,
      message: '当前系统暂不支持自动定时唤醒',
    };
  }
  if (isTestOrFixtureSchedulerMode(env, argv)) {
    return {
      supported: false,
      hidden: true,
      message: EPHEMERAL_UNSUPPORTED_MESSAGE,
    };
  }
  const binaryPath = options.binaryPath ?? resolveDefaultBinaryPath(platform, options);
  const execPath = options.execPath ?? process.execPath;
  if (isEphemeralRuntimePath(binaryPath, env) || isEphemeralRuntimePath(execPath, env)) {
    return {
      supported: false,
      hidden: false,
      message: EPHEMERAL_UNSUPPORTED_MESSAGE,
    };
  }
  return { supported: true, hidden: false };
}

export function escapeXml(value: string): string {
  return value
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&apos;');
}

export function unescapeXml(value: string): string {
  return value
    .replace(/&apos;/g, "'")
    .replace(/&quot;/g, '"')
    .replace(/&gt;/g, '>')
    .replace(/&lt;/g, '<')
    .replace(/&amp;/g, '&');
}

export function defaultExecRunner(
  command: string,
  args: readonly string[],
): Promise<SchedulerExecResult> {
  return new Promise((resolve) => {
    execFile(
      command,
      [...args],
      { windowsHide: true, shell: false, timeout: 10_000 },
      (error, stdout, stderr) => {
        const exitCode =
          error && typeof (error as NodeJS.ErrnoException & { code?: unknown }).code === 'number'
            ? (error as unknown as { code: number }).code
            : error
              ? 1
              : 0;
        resolve({
          exitCode,
          stdout: String(stdout ?? ''),
          stderr: String(stderr ?? (error ? error.message : '')),
        });
      },
    );
  });
}

export function defaultFsAdapter(): SchedulerFsAdapter {
  return {
    existsSync: (p) => fs.existsSync(p),
    readFileSync: (p, enc) => fs.readFileSync(p, enc),
    mkdirSync: (p, opts) => {
      fs.mkdirSync(p, opts);
    },
    writeFileSync: (p, content, encOrOpts) => {
      if (Buffer.isBuffer(content)) {
        if (encOrOpts && typeof encOrOpts === 'object') {
          fs.writeFileSync(p, content, encOrOpts);
        } else {
          fs.writeFileSync(p, content);
        }
      } else if (encOrOpts && typeof encOrOpts === 'object') {
        fs.writeFileSync(p, content, encOrOpts);
      } else {
        fs.writeFileSync(p, content, encOrOpts ?? 'utf8');
      }
    },
    unlinkSync: (p) => {
      fs.unlinkSync(p);
    },
    mkdtempSync: (prefix) => fs.mkdtempSync(prefix),
    rmSync: (targetPath, opts) => {
      fs.rmSync(targetPath, opts);
    },
  };
}

export function isNotFoundStderr(stderr: string, stdout = ''): boolean {
  return /does not exist|not found|no such file|cannot find|could not find|not loaded|找不到|不存在|未加载/i.test(
    `${stderr}\n${stdout}`,
  );
}

export function isDryRun(options?: OsSchedulerOptions): boolean {
  const env = options?.env ?? process.env;
  return Boolean(options?.dryRun || env.TIEBA_PRIME_SCHEDULER_DRY_RUN === '1');
}
