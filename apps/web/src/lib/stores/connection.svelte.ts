import { api, ApiError, cancelPending, configureApi, errorText, setUnauthorizedHandler } from '../api';
import { desktop, type DesktopServerConnection } from '../desktop-bridge';
import { mobile } from '../mobile-bridge';
import type { SystemHealth } from '../types';
import { loadPref, savePref } from '../utils/storage';
import { events } from './events';

export type ConnectionMode = 'local' | 'cloud';

const LOOPBACK = 'http://127.0.0.1:18765';
const LOCAL_SHELL_BACKOFF = [200, 350, 600, 1000, 1500, 2000] as const;
const LOCAL_SHELL_GRACE_RETRIES = 8;
const RESUME_THROTTLE_MS = 1500;
const RESUME_FAIL_THRESHOLD = 3;

/** leave：退出登录或换了服务器；expire：登录过期，重新登录后还能接着用 */
export type SessionEnd = 'leave' | 'expire';

function canParseUrl(raw: string): boolean {
  try {
    new URL(raw);
    return true;
  } catch {
    return false;
  }
}

/** 由本机服务或云端直接托管时走同源；打包进客户端的页面没有可用源，回落到本机端口。 */
function localBase(): string {
  const { protocol, hostname } = window.location;
  const bundled = !protocol.startsWith('http') || hostname.endsWith('tauri.localhost');
  return bundled ? LOOPBACK : '';
}

class ConnectionStore {
  mode = $state<ConnectionMode>(
    loadPref<ConnectionMode>('conn.mode', 'local', (v): v is ConnectionMode => v === 'local' || v === 'cloud'),
  );
  cloudUrl = $state(loadPref('conn.cloudUrl', ''));
  health = $state<SystemHealth | null>(null);
  status = $state<'connecting' | 'ready' | 'locked' | 'offline'>('connecting');
  error = $state<string | null>(null);
  streaming = $state(false);

  /** 登录代次：退出、过期或换服务器时加一，受保护的界面据此整体重建 */
  generation = $state(0);

  /** 连接就绪后由应用层注册的刷新动作 */
  onReady: () => void = () => {};
  /** 会话结束时由应用层注册的清场动作 */
  onEnd: (reason: SessionEnd) => void = () => {};

  #tokens = loadPref<Record<ConnectionMode, string | null>>(
    'conn.tokens',
    { local: null, cloud: null },
    (v): v is Record<ConnectionMode, string | null> => {
      if (!v || typeof v !== 'object' || Array.isArray(v)) return false;
      const o = v as Record<string, unknown>;
      return (
        (o.local === null || o.local === undefined || typeof o.local === 'string') &&
        (o.cloud === null || o.cloud === undefined || typeof o.cloud === 'string')
      );
    },
  );
  #shell: DesktopServerConnection | null = null;
  #retry: ReturnType<typeof setTimeout> | null = null;
  #attempt = 0;
  #shellRetryCount = 0;
  #resumeFailures = 0;
  #lastResumeAt = 0;
  #resuming: Promise<void> | null = null;
  #listeners: Array<() => void> = [];

  constructor() {
    events.onStatus = (online) => (this.streaming = online);
    setUnauthorizedHandler(() => {
      if (this.status !== 'locked') {
        this.status = 'locked';
        this.#end('expire');
      }
    });
    if (typeof window !== 'undefined' && typeof document !== 'undefined') {
      const wake = () => {
        const now = Date.now();
        if (now - this.#lastResumeAt < RESUME_THROTTLE_MS) return;
        this.#lastResumeAt = now;
        if (this.status === 'locked') return;
        if (this.health !== null) {
          void this.resumeCheck();
        } else if (this.status === 'offline' || (this.status === 'connecting' && this.#retry)) {
          if (this.#retry) {
            clearTimeout(this.#retry);
            this.#retry = null;
          }
          void this.#connect(undefined, true);
        }
      };
      const onVisibility = () => {
        if (document.visibilityState === 'visible') {
          wake();
        } else if (this.#retry) {
          // 页面不可见时暂停离线轮询定时器，恢复可见时立即重连
          clearTimeout(this.#retry);
          this.#retry = null;
        }
      };
      const onOffline = () => {
        if (this.status === 'ready') {
          this.status = 'offline';
          this.error = '网络已断开，等待重新连接…';
        }
      };
      const onOnline = () => {
        if (this.status === 'locked') return;
        this.#lastResumeAt = 0;
        wake();
      };
      document.addEventListener('visibilitychange', onVisibility);
      window.addEventListener('offline', onOffline);
      window.addEventListener('online', onOnline);
      window.addEventListener('pageshow', wake);
      window.addEventListener('focus', wake);
      this.#listeners.push(
        () => document.removeEventListener('visibilitychange', onVisibility),
        () => window.removeEventListener('offline', onOffline),
        () => window.removeEventListener('online', onOnline),
        () => window.removeEventListener('pageshow', wake),
        () => window.removeEventListener('focus', wake),
      );
    }
  }

  dispose(): void {
    for (const off of this.#listeners) off();
    this.#listeners = [];
    if (this.#retry) {
      clearTimeout(this.#retry);
      this.#retry = null;
    }
  }

  get baseUrl(): string {
    if (this.mode === 'cloud') return this.cloudUrl;
    return this.#shell?.baseUrl ?? localBase();
  }

  get token(): string | null {
    return (this.mode === 'local' ? this.#shell?.token : null) ?? this.#tokens[this.mode];
  }

  async start(shell?: DesktopServerConnection): Promise<void> {
    this.#shellRetryCount = 0;
    this.#resumeFailures = 0;
    await this.#connect(shell, false);
  }

  async #connect(shell: DesktopServerConnection | undefined, isRetry: boolean): Promise<void> {
    const mine = ++this.#attempt;
    if (this.#retry) {
      clearTimeout(this.#retry);
      this.#retry = null;
    }
    const isLocalShell = this.mode === 'local' && (mobile.available || desktop.available);
    // 先断开旧推流，等待新服务期间不会混进旧数据
    events.disconnect();
    this.status = 'connecting';
    this.error = null;
    try {
      if (shell) this.#shell = shell;
      else if (this.mode === 'local') {
        // 壳里的服务每次启动都会换端口和令牌，每次连接都重新问
        const found = desktop.available ? await desktop.connection() : mobile.available ? await mobile.connection() : null;
        if (mine !== this.#attempt) return;
        this.#shell = found;
      }
      configureApi({
        baseUrl: this.baseUrl,
        token: this.token,
        wsUrl: this.mode === 'local' ? (this.#shell?.wsUrl ?? null) : null,
      });
      const health = await api.health();
      if (mine !== this.#attempt) return;
      this.health = health;
      this.#shellRetryCount = 0;
      this.#resumeFailures = 0;
      if (health.auth_required && !this.token) {
        this.status = 'locked';
        return;
      }
      this.status = 'ready';
      events.connect();
      this.onReady();
    } catch (error) {
      if (mine !== this.#attempt) return;
      if (error instanceof ApiError && error.status === 401) {
        this.status = 'locked';
        return;
      }
      if (isLocalShell && this.health === null) {
        const nextCount = isRetry ? this.#shellRetryCount + 1 : 1;
        this.#shellRetryCount = nextCount;
        const delay = LOCAL_SHELL_BACKOFF[Math.min(nextCount - 1, LOCAL_SHELL_BACKOFF.length - 1)];
        if (nextCount <= LOCAL_SHELL_GRACE_RETRIES) {
          this.status = 'connecting';
          this.error = null;
        } else {
          this.status = 'offline';
          this.error = errorText(error);
        }
        this.#retry = setTimeout(() => void this.#connect(undefined, true), delay);
        return;
      }
      this.status = 'offline';
      this.error = errorText(error);
      this.#retry = setTimeout(() => void this.#connect(undefined, true), isLocalShell ? 2000 : 8000);
    }
  }

  /** 前台静默自愈探测：保持当前页面不动，原生服务端口/令牌变化时无感切换并恢复推流 */
  async resumeCheck(): Promise<void> {
    if (this.status === 'locked' || this.health === null) return;
    if (this.#resuming) return this.#resuming;
    if (this.#retry) {
      clearTimeout(this.#retry);
      this.#retry = null;
    }
    const mine = this.#attempt;
    const task: Promise<void> = (async () => {
      try {
        let endpointChanged = false;
        if (this.mode === 'local' && (desktop.available || mobile.available)) {
          const prevBase = this.#shell?.baseUrl ?? null;
          const prevToken = this.#shell?.token ?? null;
          const prevWs = this.#shell?.wsUrl ?? null;
          const found = desktop.available ? await desktop.connection() : await mobile.connection();
          if (mine !== this.#attempt) return;
          if (found) {
            endpointChanged =
              found.baseUrl !== prevBase ||
              found.token !== prevToken ||
              (found.wsUrl ?? null) !== prevWs;
            this.#shell = found;
            if (endpointChanged) {
              configureApi({
                baseUrl: this.baseUrl,
                token: this.token,
                wsUrl: found.wsUrl ?? null,
              });
            }
          }
        }
        const health = await api.health();
        if (mine !== this.#attempt) return;
        const wasOffline = this.status !== 'ready';
        this.health = health;
        this.#resumeFailures = 0;
        this.error = null;
        if (health.auth_required && !this.token) {
          this.status = 'locked';
          this.#end('expire');
          return;
        }
        this.status = 'ready';
        if (endpointChanged) {
          events.connect();
        } else {
          events.wake();
        }
        if (wasOffline || endpointChanged) {
          this.onReady();
        }
      } catch (error) {
        if (mine !== this.#attempt) return;
        if (error instanceof ApiError && error.status === 401) {
          this.status = 'locked';
          this.#end('expire');
          return;
        }
        this.#resumeFailures += 1;
        const delay = LOCAL_SHELL_BACKOFF[Math.min(this.#resumeFailures - 1, LOCAL_SHELL_BACKOFF.length - 1)];
        if (this.#resumeFailures >= RESUME_FAIL_THRESHOLD) {
          this.status = 'offline';
          this.error = errorText(error);
        }
        if (typeof document === 'undefined' || document.visibilityState === 'visible') {
          this.#retry = setTimeout(() => void this.resumeCheck(), delay);
        }
      }
    })();
    const wrapped: Promise<void> = task.finally(() => {
      if (this.#resuming === wrapped) this.#resuming = null;
    });
    this.#resuming = wrapped;
    return wrapped;
  }

  async refreshHealth(): Promise<void> {
    try {
      this.health = await api.health();
    } catch {
      // 顶部连接状态由推流负责，这里失败不打扰
    }
  }

  /** 先探测新地址能不能用，确认可用才切过去 */
  async switchTo(mode: ConnectionMode, cloudUrl = this.cloudUrl): Promise<void> {
    const url = cloudUrl.trim().replace(/\/+$/, '');
    if (mode === 'cloud') {
      const parsed = canParseUrl(url) ? new URL(url) : null;
      if (!parsed || !/^https?:$/.test(parsed.protocol)) {
        throw new ApiError('请填写完整地址，例如 https://tieba.example.com', 'bad_url', 0);
      }
      await api.health({ baseUrl: url, token: url === this.cloudUrl ? this.#tokens.cloud : null }).catch((error: unknown) => {
        if (!(error instanceof ApiError && error.status === 401)) throw error;
      });
      // 从这里起旧会话作废，先清场再换地址
      this.#end('leave');
      // 令牌只属于签发它的服务器，换地址必须重新登录
      if (url !== this.cloudUrl) this.#saveToken('cloud', null);
      this.cloudUrl = url;
      savePref('conn.cloudUrl', url);
    }
    if (mode === 'local') this.#end('leave');
    this.mode = mode;
    savePref('conn.mode', mode);
    await this.start();
  }

  async login(password: string): Promise<void> {
    const { token } = await api.login(password, this.baseUrl);
    this.#saveToken(this.mode, token);
    await this.start();
  }

  /** 本机 Token 模式下重新填入并验证访问令牌，避免鉴权失败后无恢复入口。 */
  async applyLocalToken(rawToken: string): Promise<void> {
    const token = rawToken.trim();
    if (!token) {
      throw new ApiError('请填写本机访问令牌', 'bad_token', 0);
    }
    const baseUrl = this.baseUrl;
    const prev = this.#tokens.local;
    await api.health({ baseUrl, token });
    this.#saveToken('local', token);
    try {
      await this.start();
      if (this.status === 'locked') {
        this.#saveToken('local', prev);
        throw new ApiError('本机访问令牌无效，请检查后重试', 'unauthorized', 401);
      }
    } catch (error) {
      if (this.#tokens.local === token) this.#saveToken('local', prev);
      throw error;
    }
  }

  async logout(): Promise<void> {
    const baseUrl = this.baseUrl.replace(/\/+$/, '');
    const token = this.token;
    if (token) {
      // 尽最大努力通知服务端立即撤销会话；离线或超时也不阻塞本地退出
      const controller = new AbortController();
      const timer = setTimeout(() => controller.abort(), 3000);
      try {
        await fetch(`${baseUrl}/api/auth/logout`, {
          method: 'POST',
          headers: {
            Accept: 'application/json',
            Authorization: `Bearer ${token}`,
          },
          signal: controller.signal,
        });
      } catch {
        // 离线或服务已不可达时仍清空本地令牌
      } finally {
        clearTimeout(timer);
      }
    }
    this.#end('leave');
    this.#saveToken(this.mode, null);
    await this.start();
  }

  #end(reason: SessionEnd): void {
    this.#attempt += 1;
    cancelPending();
    events.disconnect();
    this.generation += 1;
    this.onEnd(reason);
  }

  #saveToken(mode: ConnectionMode, token: string | null): void {
    this.#tokens = { ...this.#tokens, [mode]: token };
    savePref('conn.tokens', this.#tokens);
  }
}

export const connection = new ConnectionStore();

if (import.meta.hot) {
  import.meta.hot.dispose(() => {
    connection.dispose();
  });
}
