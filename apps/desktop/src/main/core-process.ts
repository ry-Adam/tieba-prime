import { spawn, type ChildProcess } from 'node:child_process';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import type {
  CoreFailureInfo,
  CoreLifecycleStatus,
  ServerConnectionInfo,
} from '../shared/types';
import {
  CORE_FAILURE_COPY,
  CoreProcessError,
  GRACEFUL_SHUTDOWN_TIMEOUT_MS,
  HEALTH_POLL_INTERVAL_MS,
  HEALTH_TIMEOUT_MS,
  MAX_RESTARTS_IN_WINDOW,
  RESTART_WINDOW_MS,
  buildManagedChildEnv,
  buildSqliteDatabaseUrl,
  classifyCoreFailure,
  findFreePort,
  getCoreFailureInfo,
  isSafeCookieValue,
  isStrictLoopbackHost,
  killChildProcessTree,
  loadOrCreateMasterKey,
  redactSensitive,
  resolveCoreBinaryPath,
  resolveWebDirCandidate,
  toWsUrl,
  type CoreProcessOptions,
} from './core-process/helpers';

export {
  CORE_FAILURE_COPY,
  CoreProcessError,
  buildManagedChildEnv,
  buildSqliteDatabaseUrl,
  classifyCoreFailure,
  getCoreFailureInfo,
  loadOrCreateMasterKey,
  redactSensitive,
  resolveWebDirCandidate,
};
export type { CoreProcessOptions };

export function validateDevServerUrl(rawUrl: string, isPackaged: boolean): string {
  if (isPackaged) {
    throw new Error('正式版禁止通过环境变量连接外部开发核心服务');
  }
  const trimmed = rawUrl.trim();
  if (!trimmed || /[\x00-\x1f\x7f]/.test(trimmed) || trimmed.startsWith('\\')) {
    throw new Error('开发核心服务地址格式无效');
  }
  let parsed: URL;
  try {
    parsed = new URL(trimmed);
  } catch {
    throw new Error('开发核心服务地址无法解析');
  }
  if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') {
    throw new Error('开发核心服务地址仅支持 http/https 协议');
  }
  if (parsed.username !== '' || parsed.password !== '') {
    throw new Error('开发核心服务地址不允许包含凭据');
  }
  if (parsed.search || parsed.hash) {
    throw new Error('开发核心服务地址不允许包含查询参数或片段');
  }
  if (!isStrictLoopbackHost(parsed.hostname)) {
    throw new Error('开发核心服务地址仅允许本机回环地址');
  }
  return parsed.pathname === '/' ? parsed.origin : parsed.toString().replace(/\/+$/, '');
}

function detectPackaged(explicit?: boolean): boolean {
  if (typeof explicit === 'boolean') return explicit;
  try {
    // eslint-disable-next-line @typescript-eslint/no-require-imports
    const electron = require('electron') as { app?: { isPackaged?: boolean } };
    return electron?.app?.isPackaged === true;
  } catch {
    return false;
  }
}

export class CoreProcessManager {
  private readonly options: CoreProcessOptions;
  private child: ChildProcess | null = null;
  private connection: ServerConnectionInfo | null = null;
  private stopping = false;
  private restartTimer: NodeJS.Timeout | null = null;
  private restartTimestamps: number[] = [];
  private localToken: string | null = null;
  private masterKey: string | null = null;
  private bridgeSecret: string | null = null;
  private status: CoreLifecycleStatus = 'stopped';
  private lastFailure: CoreFailureInfo | null = null;

  constructor(options: CoreProcessOptions) {
    this.options = options;
  }

  getConnectionInfo(): ServerConnectionInfo {
    if (!this.connection) {
      throw new Error('本地核心服务尚未就绪');
    }
    return { ...this.connection };
  }

  getStatus(): CoreLifecycleStatus {
    return this.status;
  }

  getLastFailure(): CoreFailureInfo | null {
    return this.lastFailure ? { ...this.lastFailure } : null;
  }

  getRuntimeSecrets(): Array<string | null> {
    return [this.localToken, this.masterKey, this.bridgeSecret];
  }

  async start(): Promise<ServerConnectionInfo> {
    this.stopping = false;

    const devServerUrl = process.env.TIEBA_PRIME_DEV_SERVER_URL?.trim();
    if (devServerUrl) {
      const normalized = validateDevServerUrl(
        devServerUrl,
        detectPackaged(this.options.isPackaged),
      );
      const devToken = process.env.TIEBA_PRIME_DEV_SERVER_TOKEN?.trim() || null;
      this.localToken = devToken;
      this.bridgeSecret = null;
      this.connection = {
        baseUrl: normalized,
        wsUrl: toWsUrl(normalized),
        token: devToken,
        mode: 'dev_external',
        managed: false,
      };
      this.setStatus('starting', '正在连接开发环境核心服务');
      const health = await this.waitForHealth(normalized, devToken, HEALTH_TIMEOUT_MS);
      this.connection.version = health?.version;
      this.setStatus('ready', '已连接本地开发服务', this.connection);
      return this.getConnectionInfo();
    }

    return this.spawnManagedProcess();
  }

  async stop(): Promise<void> {
    this.stopping = true;
    if (this.restartTimer) {
      clearTimeout(this.restartTimer);
      this.restartTimer = null;
    }

    const child = this.child;
    this.child = null;
    this.bridgeSecret = null;
    if (!child || child.exitCode !== null || child.killed) {
      this.setStatus('stopped');
      return;
    }

    await new Promise<void>((resolve) => {
      let settled = false;
      const done = () => {
        if (settled) return;
        settled = true;
        clearTimeout(killTimer);
        resolve();
      };

      child.once('exit', done);
      child.once('error', done);

      const killTimer = setTimeout(() => {
        killChildProcessTree(child, done);
      }, GRACEFUL_SHUTDOWN_TIMEOUT_MS);

      if (process.platform === 'win32' && typeof child.pid === 'number' && child.pid > 0) {
        // On Windows, child.kill('SIGTERM') only kills the parent and can orphan child processes.
        killChildProcessTree(child, done);
        return;
      }

      try {
        child.kill('SIGTERM');
      } catch {
        done();
      }
    });

    this.setStatus('stopped');
  }

  async fetchCoreApi<T = unknown>(
    apiPath: string,
    init: RequestInit = {},
  ): Promise<{ ok: boolean; status: number; data?: T; error?: string }> {
    const conn = this.getConnectionInfo();
    const base = new URL(conn.baseUrl);
    const target = new URL(apiPath, base);
    if (
      target.origin !== base.origin ||
      !apiPath.startsWith('/') ||
      apiPath.startsWith('//') ||
      /[\x00-\x1f\x7f\\]/.test(apiPath)
    ) {
      return { ok: false, status: 0, error: '非法的内部接口路径' };
    }
    const targetUrl = target.toString();
    const headers = new Headers(init.headers);
    if (!headers.has('Content-Type') && init.body) {
      headers.set('Content-Type', 'application/json');
    }
    if (conn.token && !headers.has('Authorization')) {
      headers.set('Authorization', `Bearer ${conn.token}`);
    }

    try {
      const response = await fetch(targetUrl, {
        ...init,
        headers,
        redirect: 'error',
      });
      const text = await response.text();
      let parsed: Record<string, unknown> | undefined;
      if (text) {
        try {
          parsed = JSON.parse(text) as Record<string, unknown>;
        } catch {
          parsed = undefined;
        }
      }

      if (!response.ok) {
        const message =
          (typeof parsed?.error === 'string' && parsed.error) ||
          `请求失败（HTTP ${response.status}）`;
        return { ok: false, status: response.status, error: message };
      }

      if (parsed && 'ok' in parsed && parsed.ok === false) {
        const message =
          typeof parsed.error === 'string' ? parsed.error : '核心服务返回失败';
        return { ok: false, status: response.status, error: message };
      }

      const payload =
        parsed && 'data' in parsed ? (parsed.data as T) : (parsed as unknown as T);
      return { ok: true, status: response.status, data: payload };
    } catch (error) {
      const msg = error instanceof Error ? error.message : String(error);
      return {
        ok: false,
        status: 0,
        error: redactSensitive(msg, [conn.token, this.masterKey, this.bridgeSecret]),
      };
    }
  }

  /**
   * Main-process-only one-way cookie fetch for pre-injecting embedded Tieba tabs.
   * Never expose bridgeSecret or returned cookies via IPC, preload, or renderer state.
   */
  async fetchDesktopAccountCookies(
    accountId: string,
    timeoutMs = 1_500,
  ): Promise<{ skipped: boolean; bduss?: string; stoken?: string } | null> {
    const trimmedId = typeof accountId === 'string' ? accountId.trim() : '';
    if (!trimmedId) return null;
    if (
      !this.connection ||
      !this.connection.managed ||
      this.connection.mode !== 'desktop_local' ||
      !this.bridgeSecret
    ) {
      return null;
    }

    let targetUrl: string;
    try {
      const base = new URL(this.connection.baseUrl);
      if (!isStrictLoopbackHost(base.hostname)) {
        return null;
      }
      targetUrl = new URL('/api/internal/desktop/account-cookies', base).toString();
    } catch {
      return null;
    }

    try {
      const response = await fetch(targetUrl, {
        method: 'POST',
        headers: {
          'Content-Type': 'application/json',
          'X-Tieba-Desktop-Bridge-Secret': this.bridgeSecret,
        },
        body: JSON.stringify({ account_id: trimmedId }),
        redirect: 'error',
        signal: AbortSignal.timeout(timeoutMs),
      });
      if (!response.ok) {
        return null;
      }
      const parsed = (await response.json().catch(() => null)) as Record<string, unknown> | null;
      if (!parsed) return null;
      const data =
        parsed.data && typeof parsed.data === 'object'
          ? (parsed.data as Record<string, unknown>)
          : parsed;
      if (data.skipped === true) {
        return { skipped: true };
      }
      const bdussRaw = typeof data.bduss === 'string' ? data.bduss.trim() : '';
      const stokenRaw = typeof data.stoken === 'string' ? data.stoken.trim() : '';
      if (!isSafeCookieValue(bdussRaw)) {
        return { skipped: true };
      }
      if (isSafeCookieValue(stokenRaw)) {
        return { skipped: false, bduss: bdussRaw, stoken: stokenRaw };
      }
      return { skipped: false, bduss: bdussRaw };
    } catch {
      // Never log cookies, bridge secret, or raw response payloads.
      return null;
    }
  }

  private resolveWebDir(): string | null {
    return resolveWebDirCandidate([
      process.env.TIEBA_PRIME_WEB_DIR,
      this.options.resourcesPath
        ? path.join(this.options.resourcesPath, 'web')
        : null,
      path.resolve(__dirname, '../../resources/web'),
      path.resolve(__dirname, '../../../../apps/web/dist'),
    ]);
  }

  private async spawnManagedProcess(): Promise<ServerConnectionInfo> {
    const binaryPath = resolveCoreBinaryPath(__dirname, this.options.resourcesPath);
    const port = await findFreePort();
    const token = crypto.randomBytes(32).toString('hex');
    const bridgeSecret = crypto.randomBytes(32).toString('hex');
    const masterKey = loadOrCreateMasterKey(this.options.userDataDir);
    const dbPath = path.join(this.options.userDataDir, 'tieba-prime.db');
    const databaseUrl = buildSqliteDatabaseUrl(dbPath);
    const webDir = this.resolveWebDir();

    fs.mkdirSync(this.options.userDataDir, { recursive: true });

    this.localToken = token;
    this.masterKey = masterKey;
    this.bridgeSecret = bridgeSecret;
    const baseUrl = `http://127.0.0.1:${port}`;
    this.connection = {
      baseUrl,
      wsUrl: toWsUrl(baseUrl),
      token,
      mode: 'desktop_local',
      managed: true,
    };

    // Never pass secrets (token / master key / bridge secret) on CLI argv where process lists can read them.
    const args = [
      '--host',
      '127.0.0.1',
      '--port',
      String(port),
      '--mode',
      'desktop_local',
      '--database-url',
      databaseUrl,
    ];

    this.setStatus('starting', '正在启动本地核心服务');

    const childEnv = buildManagedChildEnv(process.env, {
      TIEBA_PRIME_HOST: '127.0.0.1',
      TIEBA_PRIME_PORT: String(port),
      TIEBA_PRIME_MODE: 'desktop_local',
      TIEBA_PRIME_DATABASE_URL: databaseUrl,
      TIEBA_PRIME_LOCAL_TOKEN: token,
      TIEBA_PRIME_MASTER_KEY: masterKey,
      TIEBA_PRIME_DESKTOP_BRIDGE_SECRET: bridgeSecret,
      ...(webDir ? { TIEBA_PRIME_WEB_DIR: webDir } : {}),
    });

    const child = spawn(binaryPath, args, {
      stdio: ['ignore', 'pipe', 'pipe'],
      windowsHide: true,
      shell: false,
      env: childEnv,
    });
    this.child = child;

    child.stdout?.setEncoding('utf8');
    child.stdout?.on('data', (chunk: string) => {
      const safe = redactSensitive(chunk.trim(), [
        this.localToken,
        this.masterKey,
        this.bridgeSecret,
      ]);
      if (safe) {
        this.options.onLog?.('core-stdout', safe);
        console.log(`[core] ${safe}`);
      }
    });

    child.stderr?.setEncoding('utf8');
    child.stderr?.on('data', (chunk: string) => {
      const safe = redactSensitive(chunk.trim(), [
        this.localToken,
        this.masterKey,
        this.bridgeSecret,
      ]);
      if (safe) {
        this.options.onLog?.('core-stderr', safe);
        console.warn(`[core] ${safe}`);
      }
    });

    let exitedEarly: CoreFailureInfo | null = null;
    child.once('exit', (code, signal) => {
      const isCurrent = this.child === child;
      if (isCurrent) {
        this.child = null;
      }
      this.options.onLog?.(
        'core',
        `core process exited (code=${code ?? 'null'}, signal=${signal ?? 'null'})`,
      );
      exitedEarly = getCoreFailureInfo('unexpected_exit');
      if (!this.stopping && isCurrent) {
        this.scheduleRestart(exitedEarly);
      }
    });

    child.once('error', (err) => {
      const safe = redactSensitive(err.message, [
        this.localToken,
        this.masterKey,
        this.bridgeSecret,
      ]);
      this.options.onLog?.('core', `core spawn error: ${safe}`);
      const classified = classifyCoreFailure(err);
      exitedEarly = classified;
      if (!this.stopping && this.child === child) {
        this.child = null;
        this.setStatus('error', classified.title, undefined, classified);
      }
    });

    try {
      const health = await this.waitForHealth(
        baseUrl,
        token,
        HEALTH_TIMEOUT_MS,
        () => exitedEarly,
      );
      if (this.connection) {
        this.connection.version = health?.version;
      }
      this.lastFailure = null;
      this.setStatus('ready', '本地核心服务已就绪', this.connection);
      return this.getConnectionInfo();
    } catch (error) {
      if (!this.stopping) {
        const failure = classifyCoreFailure(error);
        this.setStatus('error', failure.title, undefined, failure);
        throw new CoreProcessError(failure.category);
      }
      throw error;
    }
  }

  private scheduleRestart(failure: CoreFailureInfo): void {
    const now = Date.now();
    this.restartTimestamps = this.restartTimestamps.filter(
      (ts) => now - ts < RESTART_WINDOW_MS,
    );

    if (this.restartTimestamps.length >= MAX_RESTARTS_IN_WINDOW) {
      this.setStatus('error', failure.title, undefined, failure);
      return;
    }

    this.restartTimestamps.push(now);
    const attempt = this.restartTimestamps.length;
    const delayMs = Math.min(500 * attempt * attempt, 5_000);
    this.setStatus(
      'restarting',
      `${failure.title}，将于 ${(delayMs / 1000).toFixed(1)} 秒后自动恢复（第 ${attempt} 次）`,
      undefined,
      failure,
    );

    if (this.restartTimer) {
      clearTimeout(this.restartTimer);
    }
    this.restartTimer = setTimeout(() => {
      this.restartTimer = null;
      if (this.stopping) return;
      void this.spawnManagedProcess().catch((err) => {
        const classified = classifyCoreFailure(err);
        const msg = err instanceof Error ? err.message : String(err);
        const safe = redactSensitive(msg, [
          this.localToken,
          this.masterKey,
          this.bridgeSecret,
        ]);
        this.options.onLog?.('core', `auto-restart failed: ${classified.category} ${safe}`);
        console.error('[core] restart failed:', classified.category);
        this.setStatus('error', classified.title, undefined, classified);
      });
    }, delayMs);
  }

  private async waitForHealth(
    baseUrl: string,
    token: string | null,
    timeoutMs: number,
    abortReason?: () => CoreFailureInfo | null,
  ): Promise<{ version?: string } | null> {
    const deadline = Date.now() + timeoutMs;
    const healthUrl = new URL('/api/health', baseUrl).toString();

    while (Date.now() < deadline && !this.stopping) {
      const earlyFailure = abortReason?.();
      if (earlyFailure) {
        throw new CoreProcessError(earlyFailure.category);
      }

      try {
        const headers: Record<string, string> = {};
        if (token) {
          headers.Authorization = `Bearer ${token}`;
        }
        const controller = new AbortController();
        const reqTimer = setTimeout(() => controller.abort(), 1_500);
        try {
          const response = await fetch(healthUrl, {
            method: 'GET',
            headers,
            redirect: 'error',
            signal: controller.signal,
          });
          if (response.ok) {
            const payload = (await response.json().catch(() => null)) as
              | { data?: { version?: string }; version?: string }
              | null;
            const version = payload?.data?.version ?? payload?.version;
            return { version };
          }
        } finally {
          clearTimeout(reqTimer);
        }
      } catch {
        // Retry until timeout.
      }

      await new Promise((resolve) => setTimeout(resolve, HEALTH_POLL_INTERVAL_MS));
    }

    throw new CoreProcessError('startup_timeout');
  }

  private setStatus(
    status: CoreLifecycleStatus,
    message?: string,
    connection?: ServerConnectionInfo,
    failure?: CoreFailureInfo,
  ): void {
    this.status = status;
    if (status === 'ready' || status === 'stopped') {
      this.lastFailure = null;
    } else if (failure) {
      this.lastFailure = { ...failure };
    }
    this.options.onStatusChange?.(
      status,
      message,
      connection ? { ...connection } : undefined,
      failure ? { ...failure } : undefined,
    );
  }
}
