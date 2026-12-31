import { collapseRepeats } from '../utils/error';
import { createTimeoutSignal } from '../utils/fetch';
import { mobile } from '../mobile-bridge';

export class ApiError extends Error {
  constructor(
    message: string,
    readonly code: string,
    readonly status: number,
  ) {
    super(message);
    this.name = 'ApiError';
  }
}

export interface Endpoint {
  /** 空字符串表示同源 */
  baseUrl: string;
  token: string | null;
  /** 桌面壳会直接给出推流地址；其余情况由 baseUrl 推导 */
  wsUrl: string | null;
}

export type Query = Record<string, string | number | boolean | null | undefined>;

export interface RequestOptions {
  query?: Query;
  body?: unknown;
  /** 原样发送的二进制请求体（优先于 `body`） */
  rawBody?: Blob;
  timeoutMs?: number;
  /** 探测其他服务器时覆盖当前连接 */
  target?: { baseUrl: string; token: string | null };
  /** 仅用于读取 X-Has-More 等响应头 */
  onResponse?: (response: Response) => void;
}

export type Ok = { ok: true };

export interface ListPage<T> {
  items: T[];
  /** null 表示服务没有说明，要翻到空页才知道到底了 */
  has_more: boolean | null;
}

export interface ExportThreadImagesResult {
  filename: string;
  imageCount: number;
  skippedCount: number;
  location?: string;
}

/** 涉及模型推理的接口允许更久 */
export const MODEL_TIMEOUT = 180_000;

export const STATUS_TEXT: Record<number, string> = {
  401: '需要登录后才能继续',
  403: '没有权限执行这个操作',
  404: '内容不存在或已被删除',
  429: '操作太频繁，请稍后再试',
};

let endpoint: Endpoint = { baseUrl: '', token: null, wsUrl: null };
let onUnauthorized: () => void = () => {};

/** 换服务器或退出登录时整批作废，旧服务的回应不会落进新会话 */
let session = new AbortController();

/** 正在路上的读取：同一地址短时间内再次请求时共用同一个回应 */
const inflight = new Map<string, { at: number; task: Promise<unknown> }>();
const JOIN_WINDOW_MS = 4_000;

/** 供同目录模块（如 SSE 流式请求）读取当前连接配置。 */
export function getEndpoint(): Endpoint {
  return endpoint;
}

/** 供同目录模块监听会话切换中断信号。 */
export function getSessionSignal(): AbortSignal {
  return session.signal;
}

/** 供同目录模块在 401 时触发统一未登录回调。 */
export function notifyUnauthorized(): void {
  onUnauthorized();
}

/** 只读快照：供 WebSocket 建连前判断是否需要先换取单次短期票据。 */
export function hasAuthToken(): boolean {
  return Boolean(endpoint.token);
}

export function cancelPending(): void {
  session.abort();
  session = new AbortController();
  inflight.clear();
}

export function configureApi(next: Endpoint): void {
  endpoint = { ...next, baseUrl: next.baseUrl.replace(/\/+$/, '') };
  inflight.clear();
}

export function setUnauthorizedHandler(handler: () => void): void {
  onUnauthorized = handler;
}

/** 浏览器无法给 WebSocket 加请求头，有鉴权令牌时先换取单次短期票据（ticket），严禁把长期令牌放进 URL。 */
export function eventStreamUrl(ticket?: string): string {
  // 云端可能挂在子路径下，拼接时要保留它
  const url = new URL(endpoint.wsUrl ?? (endpoint.baseUrl || window.location.origin));
  if (!url.pathname.endsWith('/api/ws')) url.pathname = `${url.pathname.replace(/\/+$/, '')}/api/ws`;
  url.protocol = url.protocol === 'https:' || url.protocol === 'wss:' ? 'wss:' : 'ws:';
  if (ticket) url.searchParams.set('ticket', ticket);
  return url.toString();
}

export async function request<T>(method: string, path: string, options: RequestOptions = {}): Promise<T> {
  const target = options.target ?? endpoint;
  const params = new URLSearchParams();
  for (const [key, value] of Object.entries(options.query ?? {})) {
    if (value !== null && value !== undefined && value !== '') params.set(key, String(value));
  }
  const search = params.size > 0 ? `?${params}` : '';
  const headers: Record<string, string> = { Accept: 'application/json' };
  if (target.token) headers.Authorization = `Bearer ${target.token}`;
  if (options.rawBody) headers['Content-Type'] = 'application/octet-stream';
  else if (options.body !== undefined) headers['Content-Type'] = 'application/json';

  // 探测别的服务器不属于当前会话，不随切换作废
  const owner = options.target ? null : session.signal;
  const abort = new AbortController();
  let timedOut = false;
  const cancel = () => abort.abort();
  const timer = setTimeout(() => {
    timedOut = true;
    cancel();
  }, options.timeoutMs ?? 30_000);
  owner?.addEventListener('abort', cancel);

  let response: Response;
  let text: string;
  try {
    response = await fetch(`${target.baseUrl}${path}${search}`, {
      method,
      headers,
      body: options.rawBody ?? (options.body === undefined ? undefined : JSON.stringify(options.body)),
      signal: abort.signal,
    });
    text = await response.text();
  } catch {
    if (owner?.aborted) throw new ApiError('连接已经切换', 'cancelled', 0);
    throw timedOut
      ? new ApiError('等待太久没有回应，请重试', 'timeout', 0)
      : new ApiError('连接不上服务，请检查网络或「设置 › 外观与连接」', 'network', 0);
  } finally {
    clearTimeout(timer);
    owner?.removeEventListener('abort', cancel);
  }
  if (owner?.aborted) throw new ApiError('连接已经切换', 'cancelled', 0);
  options.onResponse?.(response);

  let payload: unknown = null;
  let parsed = false;
  try {
    payload = text ? JSON.parse(text) : null;
    parsed = true;
  } catch {
    // 网关错误页等非 JSON 内容，走下面的状态码文案
  }
  const envelope =
    payload !== null && typeof payload === 'object' ? (payload as Record<string, unknown>) : null;

  if (!response.ok || (envelope?.ok === false && typeof envelope.error === 'string')) {
    if (response.status === 401 && !options.target) onUnauthorized();
    throw new ApiError(
      typeof envelope?.error === 'string'
        ? envelope.error
        : (STATUS_TEXT[response.status] ?? `服务暂时出错（${response.status}）`),
      typeof envelope?.code === 'string' ? envelope.code : 'http_error',
      response.status,
    );
  }
  if (!parsed) throw new ApiError('这个地址没有返回贴吧 Prime 的数据，请检查服务器地址', 'bad_payload', response.status);
  return (envelope?.ok === true && 'data' in envelope ? envelope.data : payload) as T;
}

export function get<T>(path: string, query?: Query, timeoutMs?: number): Promise<T> {
  const key = JSON.stringify([endpoint.baseUrl, endpoint.token, path, query ?? null, timeoutMs ?? null]);
  const running = inflight.get(key);
  if (running && Date.now() - running.at < JOIN_WINDOW_MS) return running.task as Promise<T>;
  const task = request<T>('GET', path, { query, timeoutMs });
  const entry = { at: Date.now(), task };
  inflight.set(key, entry);
  const clear = () => {
    if (inflight.get(key) === entry) inflight.delete(key);
  };
  task.then(clear, clear);
  return task;
}

/** 写操作完成后，之前发出的读取可能还是旧数据，后续读取不再搭车 */
export async function write<T>(method: string, path: string, options: RequestOptions): Promise<T> {
  try {
    return await request<T>(method, path, options);
  } finally {
    inflight.clear();
  }
}

export const post = <T>(path: string, body?: unknown, timeoutMs?: number) =>
  write<T>('POST', path, { body: body ?? {}, timeoutMs });
export const postBinary = <T>(path: string, rawBody: Blob) => write<T>('POST', path, { rawBody });
export const put = <T>(path: string, body: unknown) => write<T>('PUT', path, { body });
export const patch = <T>(path: string, body: unknown) => write<T>('PATCH', path, { body });
export const del = (path: string, body?: unknown) => write<{ deleted: true }>('DELETE', path, { body });
export const seg = encodeURIComponent;

/** 带鉴权头的纯文本文件拉取（CSV / JSON 导出） */
export async function downloadText(
  path: string,
  query?: Query,
): Promise<{ text: string; filename: string; contentType: string }> {
  const params = new URLSearchParams();
  for (const [key, value] of Object.entries(query ?? {})) {
    if (value !== null && value !== undefined && value !== '') params.set(key, String(value));
  }
  const search = params.size > 0 ? `?${params}` : '';
  const headers: Record<string, string> = {};
  if (endpoint.token) headers.Authorization = `Bearer ${endpoint.token}`;
  const reqTimeout = createTimeoutSignal(30_000, session.signal);
  let response: Response;
  try {
    response = await fetch(`${endpoint.baseUrl}${path}${search}`, {
      method: 'GET',
      headers,
      signal: reqTimeout.signal,
    });
  } catch {
    if (session.signal.aborted) throw new ApiError('连接已经切换', 'cancelled', 0);
    throw reqTimeout.didTimeout()
      ? new ApiError('等待太久没有回应，请重试', 'timeout', 0)
      : new ApiError('连接不上服务，请检查网络或「设置 › 外观与连接」', 'network', 0);
  } finally {
    reqTimeout.cleanup();
  }
  if (!response.ok) {
    if (response.status === 401) onUnauthorized();
    let message = STATUS_TEXT[response.status] ?? `导出失败（${response.status}）`;
    try {
      const payload = (await response.json()) as Record<string, unknown>;
      if (typeof payload?.error === 'string') message = payload.error;
    } catch {
      // 保持默认文案
    }
    throw new ApiError(message, 'http_error', response.status);
  }
  const disposition = response.headers.get('content-disposition') ?? '';
  const match = disposition.match(/filename="?([^";]+)"?/i);
  const contentType = response.headers.get('content-type') ?? 'text/plain; charset=utf-8';
  return { text: await response.text(), filename: match?.[1] ?? 'export.txt', contentType };
}

function parseFilename(disposition: string, fallback: string): string {
  const utf8Match = disposition.match(/filename\*\s*=\s*UTF-8''([^;]+)/i);
  if (utf8Match?.[1]) {
    try {
      return decodeURIComponent(utf8Match[1].trim());
    } catch {
      // 回退到普通 filename
    }
  }
  const plainMatch = disposition.match(/filename="?([^";]+)"?/i);
  return plainMatch?.[1]?.trim() || fallback;
}

/** 带鉴权头的二进制 ZIP 文件下载（用于整帖图片打包导出） */
export async function postDownloadZip(
  path: string,
  body: unknown,
  fallbackFilename: string,
): Promise<ExportThreadImagesResult> {
  const headers: Record<string, string> = { 'Content-Type': 'application/json' };
  if (endpoint.token) headers.Authorization = `Bearer ${endpoint.token}`;
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), 180_000);
  const onAbort = () => controller.abort();
  session.signal.addEventListener('abort', onAbort, { once: true });
  try {
    const response = await fetch(`${endpoint.baseUrl}${path}`, {
      method: 'POST',
      headers,
      body: JSON.stringify(body ?? {}),
      signal: controller.signal,
    });
    if (!response.ok) {
      if (response.status === 401) onUnauthorized();
      let message = STATUS_TEXT[response.status] ?? `导出失败（${response.status}）`;
      try {
        const payload = (await response.json()) as Record<string, unknown>;
        if (typeof payload?.error === 'string') message = payload.error;
      } catch {
        // 保持默认文案
      }
      throw new ApiError(message, 'http_error', response.status);
    }
    const disposition = response.headers.get('content-disposition') ?? '';
    const filename = parseFilename(disposition, fallbackFilename);
    const imageCount =
      Number.parseInt(
        response.headers.get('x-export-image-count') ?? response.headers.get('x-image-count') ?? '0',
        10,
      ) || 0;
    const skippedCount =
      Number.parseInt(
        response.headers.get('x-export-skipped-count') ?? response.headers.get('x-skipped-count') ?? '0',
        10,
      ) || 0;
    const blob = await response.blob();
    let location: string | undefined;
    if (mobile.available) {
      const base64 = await new Promise<string>((resolve, reject) => {
        const reader = new FileReader();
        reader.onload = () => {
          const result = typeof reader.result === 'string' ? reader.result : '';
          const comma = result.indexOf(',');
          resolve(comma >= 0 ? result.slice(comma + 1) : result);
        };
        reader.onerror = () => reject(reader.error ?? new Error('读取导出文件失败'));
        reader.readAsDataURL(blob);
      });
      const saved = await mobile.saveFile(filename, blob.type || 'application/zip', base64);
      location = saved.location || undefined;
    } else {
      const url = URL.createObjectURL(blob);
      const anchor = document.createElement('a');
      anchor.href = url;
      anchor.download = filename;
      document.body.appendChild(anchor);
      anchor.click();
      anchor.remove();
      setTimeout(() => URL.revokeObjectURL(url), 10_000);
    }
    return { filename, imageCount, skippedCount, location };
  } catch (error) {
    if (session.signal.aborted) throw new ApiError('', 'cancelled', 0);
    throw error;
  } finally {
    clearTimeout(timer);
    session.signal.removeEventListener('abort', onAbort);
  }
}

export async function getPage<T>(path: string, query: Query): Promise<ListPage<T>> {
  let headerHasMore: boolean | null = null;
  const raw = await request<T[] | { items: T[]; has_more?: boolean }>('GET', path, {
    query,
    onResponse: (res) => {
      const hdr = res.headers.get('X-Has-More');
      if (hdr === 'true') headerHasMore = true;
      else if (hdr === 'false') headerHasMore = false;
    },
  });
  const bodyHasMore = Array.isArray(raw) ? null : (raw.has_more ?? null);
  return {
    items: Array.isArray(raw) ? raw : (raw.items ?? []),
    has_more: headerHasMore ?? bodyHasMore,
  };
}

export async function getOptional<T>(path: string, query?: Query, timeoutMs?: number): Promise<T | null> {
  try {
    return await get<T>(path, query, timeoutMs);
  } catch (error) {
    if (error instanceof ApiError && error.status === 404) return null;
    throw error;
  }
}

/** 只读获取当前 API 基址（去掉末尾斜杠），供媒体/头像代理拼接与请求保持一致 */
export function getApiBaseUrl(): string {
  return endpoint.baseUrl;
}

/** 构造同源流式媒体代理 URL（支持图片原图与视频 Range 分片拖动播放）；data:/blob: 直返避免无意义请求后端代理。 */
export function mediaStreamUrl(url: string, baseUrl: string = endpoint.baseUrl): string {
  if (!url || /^(data|blob):/i.test(url)) return url;
  const base = baseUrl.replace(/\/+$/, '');
  return `${base}/api/media/stream?url=${encodeURIComponent(url)}`;
}

/** 切换服务器时作废的请求返回空串，提示层会直接忽略 */
export function errorText(error: unknown): string {
  if (error instanceof ApiError && error.code === 'cancelled') return '';
  return error instanceof Error && error.message ? collapseRepeats(error.message) : '操作失败，请稍后重试';
}
