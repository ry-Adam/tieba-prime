import { ApiError, api, eventStreamUrl, hasAuthToken } from '../api';
import type { WsEvent } from '../types';

type EventOf<K extends WsEvent['type']> = Extract<WsEvent, { type: K }>;
type Payload<K extends WsEvent['type']> = EventOf<K> extends { data: infer D } ? D : undefined;
type Handler = (data: never) => void;

/** 实时推流：断线自动重连（1 秒起翻倍，最长 30 秒），回到前台或恢复联网时立即重试。 */
class EventBus {
  #handlers = new Map<string, Set<Handler>>();
  #socket: WebSocket | null = null;
  #timer: ReturnType<typeof setTimeout> | null = null;
  #attempt = 0;
  #connectEpoch = 0;
  #connecting = false;
  #wanted = false;
  #needsSync = false;
  #lastWakeAt = 0;
  #listeners: Array<() => void> = [];
  onStatus: (online: boolean) => void = () => {};
  onReconnect: () => void = () => {};

  constructor() {
    const wake = () => {
      if (!this.#wanted) return;
      const dead =
        !this.#socket ||
        this.#socket.readyState === WebSocket.CLOSED ||
        this.#socket.readyState === WebSocket.CLOSING;
      if (!dead || this.#connecting) return;
      this.wake();
    };
    const onVisibility = () => {
      if (document.visibilityState === 'visible') wake();
    };
    window.addEventListener('online', wake);
    document.addEventListener('visibilitychange', onVisibility);
    this.#listeners.push(
      () => window.removeEventListener('online', wake),
      () => document.removeEventListener('visibilitychange', onVisibility),
    );
  }

  dispose(): void {
    for (const off of this.#listeners) off();
    this.#listeners = [];
    this.disconnect();
  }

  /** 若当前应保持连接但流已断开，立即清掉退避定时器并瞬时重连（2 秒节流防风暴） */
  wake(): void {
    if (!this.#wanted) return;
    const now = Date.now();
    if (now - this.#lastWakeAt < 2000) return;
    const dead =
      !this.#socket ||
      this.#socket.readyState === WebSocket.CLOSED ||
      this.#socket.readyState === WebSocket.CLOSING;
    if (!dead || this.#connecting) return;
    this.#lastWakeAt = now;
    if (this.#socket) {
      const stale = this.#socket;
      this.#socket = null;
      stale.onopen = stale.onmessage = stale.onclose = null;
      try {
        stale.close();
      } catch {
        // 忽略关闭已失效连接时的异常
      }
    }
    if (this.#timer) {
      clearTimeout(this.#timer);
      this.#timer = null;
    }
    this.#attempt = 0;
    this.#needsSync = true;
    void this.#open();
  }

  on<K extends WsEvent['type']>(type: K, handler: (data: Payload<K>) => void): () => void {
    const set = this.#handlers.get(type) ?? new Set<Handler>();
    this.#handlers.set(type, set);
    set.add(handler as Handler);
    return () => set.delete(handler as Handler);
  }

  connect(): void {
    const epoch = ++this.#connectEpoch;
    this.#closeCurrent(false);
    this.#wanted = true;
    this.#needsSync = false;
    this.#attempt = 0;
    void this.#open(epoch);
  }

  disconnect(): void {
    this.#connectEpoch += 1;
    this.#closeCurrent(true);
  }

  #closeCurrent(notifyOffline: boolean): void {
    this.#wanted = false;
    this.#needsSync = false;
    this.#connecting = false;
    if (this.#timer) clearTimeout(this.#timer);
    this.#timer = null;
    const socket = this.#socket;
    this.#socket = null;
    if (!socket) return;
    socket.onopen = socket.onmessage = socket.onclose = null;
    socket.close();
    if (notifyOffline) this.onStatus(false);
  }

  async #open(epoch = this.#connectEpoch): Promise<void> {
    if (epoch !== this.#connectEpoch || !this.#wanted) return;
    if (this.#connecting || this.#socket) return;
    if (this.#timer) clearTimeout(this.#timer);
    this.#timer = null;
    let ticket: string | undefined;

    if (hasAuthToken()) {
      this.#connecting = true;
      try {
        const res = await api.auth.wsTicket();
        ticket = res.ticket;
      } catch (err) {
        if (epoch !== this.#connectEpoch || !this.#wanted) {
          this.#connecting = false;
          return;
        }
        // 鉴权明确失效时停止无限重连风暴
        if (err instanceof ApiError && (err.status === 401 || err.status === 403)) {
          this.#connecting = false;
          this.#wanted = false;
          this.onStatus(false);
          return;
        }
        this.#connecting = false;
        this.#retry();
        return;
      }
      if (epoch !== this.#connectEpoch || !this.#wanted) {
        this.#connecting = false;
        return;
      }
    }

    let socket: WebSocket;
    try {
      socket = new WebSocket(eventStreamUrl(ticket));
    } catch {
      if (epoch !== this.#connectEpoch || !this.#wanted) return;
      this.#connecting = false;
      this.#retry();
      return;
    }
    if (epoch !== this.#connectEpoch || !this.#wanted) {
      socket.close();
      return;
    }
    this.#connecting = false;
    this.#socket = socket;
    // 每个回调都先确认自己还是当前连接，旧服务晚到的消息一律丢弃
    socket.onopen = () => {
      if (this.#socket !== socket) return;
      this.#attempt = 0;
      const reconnected = this.#needsSync;
      this.#needsSync = false;
      this.onStatus(true);
      if (reconnected) this.onReconnect();
    };
    socket.onmessage = (message) => {
      if (this.#socket !== socket) return;
      let event: WsEvent | { type?: string; data?: unknown };
      try {
        event = JSON.parse(String(message.data)) as WsEvent;
      } catch {
        return;
      }
      if (!event || typeof event !== 'object' || typeof event.type !== 'string') return;
      if (event.type === 'ResyncRequired' || event.type === 'resync_required') {
        try {
          this.onReconnect();
        } catch (err) {
          console.error('[events] resync handler failed', err);
        }
        return;
      }
      const data = 'data' in event ? event.data : undefined;
      const handlers = this.#handlers.get(event.type);
      if (!handlers) return;
      // Keep the current dispatch stable if a handler changes subscriptions.
      const currentHandlers = Array.from(handlers);
      for (const handler of currentHandlers) {
        try {
          handler(data as never);
        } catch (err) {
          console.error(`[events] handler error for ${event.type}`, err);
        }
      }
    };
    socket.onclose = () => {
      if (this.#socket !== socket) return;
      this.#socket = null;
      this.onStatus(false);
      if (this.#wanted) {
        this.#needsSync = true;
        this.#retry();
      }
    };
  }

  #retry(): void {
    if (this.#timer) clearTimeout(this.#timer);
    const exp = Math.min(this.#attempt, 10);
    const delay = Math.min(30_000, 1000 * 2 ** exp) * (0.8 + Math.random() * 0.4);
    this.#attempt = Math.min(this.#attempt + 1, 10);
    this.#timer = setTimeout(() => void this.#open(), delay);
  }
}

export const events = new EventBus();

if (import.meta.hot) {
  import.meta.hot.dispose(() => {
    events.dispose();
  });
}
