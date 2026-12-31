import { spawn, type ChildProcess } from 'node:child_process';
import crypto from 'node:crypto';
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import type {
  CoreFailureCategory,
  CoreFailureInfo,
  CoreLifecycleStatus,
  ServerConnectionInfo,
} from '../../shared/types';

export const CORE_FAILURE_COPY: Readonly<Record<CoreFailureCategory, CoreFailureInfo>> =
  Object.freeze({
    missing_or_quarantined: {
      category: 'missing_or_quarantined',
      title: '后台组件似乎被安全软件拦截',
      description:
        '没有找到启动所需的本地组件，通常是火绒、Windows Defender 等安全软件误删或放进了隔离区。',
    },
    permission_denied: {
      category: 'permission_denied',
      title: '暂时没有权限启动后台组件',
      description:
        '系统阻止了贴吧 Prime 的本地组件运行，请检查安全软件拦截记录，或尝试以普通用户目录重新安装。',
    },
    startup_timeout: {
      category: 'startup_timeout',
      title: '后台组件启动超时',
      description:
        '本地服务在预期时间内没有准备好，可能正在被安全软件扫描或被其他程序短暂占用。',
    },
    unexpected_exit: {
      category: 'unexpected_exit',
      title: '后台组件意外停止了',
      description:
        '组件在启动过程中退出了。你可以先重试一次；如果反复出现，请导出诊断日志帮助我们定位。',
    },
  });

export class CoreProcessError extends Error {
  readonly failure: CoreFailureInfo;

  constructor(category: CoreFailureCategory) {
    const info = CORE_FAILURE_COPY[category];
    super(info.title);
    this.name = 'CoreProcessError';
    this.failure = info;
  }
}

export function getCoreFailureInfo(category: CoreFailureCategory): CoreFailureInfo {
  return { ...CORE_FAILURE_COPY[category] };
}

export function classifyCoreFailure(error: unknown): CoreFailureInfo {
  if (error instanceof CoreProcessError) {
    return { ...error.failure };
  }
  const errno = error as NodeJS.ErrnoException | null | undefined;
  const code = typeof errno?.code === 'string' ? errno.code.toUpperCase() : '';
  if (code === 'ENOENT' || code === 'MODULE_NOT_FOUND') {
    return getCoreFailureInfo('missing_or_quarantined');
  }
  if (code === 'EACCES' || code === 'EPERM') {
    return getCoreFailureInfo('permission_denied');
  }
  if (code === 'ETIMEDOUT') {
    return getCoreFailureInfo('startup_timeout');
  }
  const message = error instanceof Error ? error.message : String(error ?? '');
  if (/ENOENT|未找到本地核心程序|被安全软件拦截/i.test(message)) {
    return getCoreFailureInfo('missing_or_quarantined');
  }
  if (/EACCES|EPERM|没有权限/i.test(message)) {
    return getCoreFailureInfo('permission_denied');
  }
  if (/超时|timeout|ETIMEDOUT/i.test(message)) {
    return getCoreFailureInfo('startup_timeout');
  }
  return getCoreFailureInfo('unexpected_exit');
}

export interface CoreProcessOptions {
  userDataDir: string;
  resourcesPath?: string;
  isPackaged?: boolean;
  onStatusChange?: (
    status: CoreLifecycleStatus,
    message?: string,
    connection?: ServerConnectionInfo,
    failure?: CoreFailureInfo,
  ) => void;
  onLog?: (source: 'core-stdout' | 'core-stderr' | 'core', text: string) => void;
}

export const MAX_RESTARTS_IN_WINDOW = 5;
export const RESTART_WINDOW_MS = 60_000;
export const HEALTH_POLL_INTERVAL_MS = 200;
export const HEALTH_TIMEOUT_MS = 20_000;
export const GRACEFUL_SHUTDOWN_TIMEOUT_MS = 3_000;

export function redactSensitive(text: string, secrets: Array<string | null>): string {
  let result = text;
  for (const secret of secrets) {
    if (secret && secret.length >= 8) {
      result = result.split(secret).join('[REDACTED_SECRET]');
    }
  }
  result = result.replace(/(BDUSS|STOKEN)\s*[:=]\s*[^\s;,&"']+/gi, '$1=[REDACTED]');
  return result;
}

const ALLOWED_CHILD_ENV_EXACT = new Set([
  'PATH',
  'PATHEXT',
  'HOME',
  'USER',
  'LOGNAME',
  'SHELL',
  'LANG',
  'TERM',
  'TZ',
  'TMPDIR',
  'TEMP',
  'TMP',
  'DISPLAY',
  'WAYLAND_DISPLAY',
  'DBUS_SESSION_BUS_ADDRESS',
  'XAUTHORITY',
  'SYSTEMROOT',
  'WINDIR',
  'COMSPEC',
  'USERPROFILE',
  'HOMEDRIVE',
  'HOMEPATH',
  'APPDATA',
  'LOCALAPPDATA',
  'PROGRAMDATA',
  'PROGRAMFILES',
  'PROGRAMFILES(X86)',
  'HTTP_PROXY',
  'HTTPS_PROXY',
  'ALL_PROXY',
  'NO_PROXY',
  'NODE_EXTRA_CA_CERTS',
]);

const ALLOWED_CHILD_ENV_PREFIXES = ['LC_', 'XDG_', 'SSL_'];

export function buildManagedChildEnv(
  parentEnv: NodeJS.ProcessEnv,
  ownedVars: Record<string, string | undefined>,
): NodeJS.ProcessEnv {
  const env: NodeJS.ProcessEnv = {};
  for (const [key, value] of Object.entries(parentEnv)) {
    if (value === undefined) continue;
    const upper = key.toUpperCase();
    // Never inherit ambient TIEBA_PRIME_* variables (e.g., bridge secret, trace path, dev tokens).
    if (upper.startsWith('TIEBA_PRIME_')) continue;
    if (
      ALLOWED_CHILD_ENV_EXACT.has(upper) ||
      ALLOWED_CHILD_ENV_PREFIXES.some((prefix) => upper.startsWith(prefix))
    ) {
      env[key] = value;
    }
  }
  for (const [key, value] of Object.entries(ownedVars)) {
    if (value !== undefined) {
      env[key] = value;
    }
  }
  return env;
}

export function isStrictLoopbackHost(hostname: string): boolean {
  const lower = hostname.toLowerCase();
  return lower === '127.0.0.1' || lower === '::1' || lower === '[::1]';
}

export function isSafeCookieValue(value: unknown): value is string {
  return (
    typeof value === 'string' &&
    value.length > 0 &&
    !/[\x00-\x1f\x7f;]/.test(value)
  );
}

export function buildSqliteDatabaseUrl(dbPath: string): string {
  const normalized = dbPath
    .replace(/\\/g, '/')
    .replace(/%/g, '%25')
    .replace(/#/g, '%23')
    .replace(/\?/g, '%3F');
  if (normalized.startsWith('/')) {
    return `sqlite://${normalized}?mode=rwc`;
  }
  return `sqlite:///${normalized}?mode=rwc`;
}

function tightenMasterKeyPermissions(keyPath: string): void {
  if (process.platform !== 'win32') {
    try {
      fs.chmodSync(keyPath, 0o600);
    } catch {
      // Best-effort permission hardening on Unix filesystems.
    }
  }
}

export function loadOrCreateMasterKey(userDataDir: string): string {
  fs.mkdirSync(userDataDir, { recursive: true });
  const keyPath = path.join(userDataDir, 'master.key');
  if (fs.existsSync(keyPath)) {
    const existing = fs.readFileSync(keyPath, 'utf8').trim();
    if (existing.length >= 32) {
      tightenMasterKeyPermissions(keyPath);
      return existing;
    }
  }
  const generated = crypto.randomBytes(32).toString('hex');
  fs.writeFileSync(keyPath, generated, { encoding: 'utf8', mode: 0o600 });
  tightenMasterKeyPermissions(keyPath);
  return generated;
}

export function resolveWebDirCandidate(candidates: Array<string | undefined | null>): string | null {
  for (const candidate of candidates) {
    const trimmed = candidate?.trim();
    if (!trimmed) continue;
    try {
      if (fs.existsSync(path.join(trimmed, 'index.html'))) {
        return trimmed;
      }
    } catch {
      // Ignore unreadable candidate path.
    }
  }
  return null;
}

export async function findFreePort(): Promise<number> {
  return new Promise<number>((resolve, reject) => {
    const server = net.createServer();
    server.unref();
    server.once('error', reject);
    server.listen(0, '127.0.0.1', () => {
      const address = server.address();
      if (!address || typeof address === 'string') {
        server.close(() => reject(new Error('无法获取本机可用端口')));
        return;
      }
      const { port } = address;
      server.close((closeErr) => {
        if (closeErr) reject(closeErr);
        else resolve(port);
      });
    });
  });
}

export function toWsUrl(httpBaseUrl: string): string {
  const url = new URL('/api/ws', httpBaseUrl);
  url.protocol = url.protocol === 'https:' ? 'wss:' : 'ws:';
  return url.toString();
}

export function resolveCoreBinaryPath(baseDir: string, resourcesPath?: string): string {
  const binName = process.platform === 'win32' ? 'tieba-prime.exe' : 'tieba-prime';
  const candidates: string[] = [];
  if (process.env.TIEBA_PRIME_SERVER_BIN?.trim()) {
    candidates.push(process.env.TIEBA_PRIME_SERVER_BIN.trim());
  }
  if (resourcesPath) {
    candidates.push(path.join(resourcesPath, 'bin', binName));
  }
  candidates.push(path.resolve(baseDir, '../../resources/bin', binName));
  candidates.push(path.resolve(baseDir, '../../../../target/release', binName));
  candidates.push(path.resolve(baseDir, '../../../../target/debug', binName));

  for (const candidate of candidates) {
    if (fs.existsSync(candidate)) {
      return candidate;
    }
  }
  throw new CoreProcessError('missing_or_quarantined');
}

export function killChildProcessTree(child: ChildProcess, onFinish: () => void): void {
  if (process.platform === 'win32' && typeof child.pid === 'number' && child.pid > 0) {
    try {
      const killer = spawn('taskkill', ['/PID', String(child.pid), '/T', '/F'], {
        stdio: 'ignore',
        windowsHide: true,
        shell: false,
      });
      killer.once('error', () => {
        try {
          child.kill('SIGKILL');
        } catch {
          // Process may have already exited.
        }
        onFinish();
      });
      killer.once('exit', onFinish);
      return;
    } catch {
      // Fall through to direct kill below.
    }
  }
  try {
    child.kill('SIGKILL');
  } catch {
    // Process may have already exited.
  }
  onFinish();
}
