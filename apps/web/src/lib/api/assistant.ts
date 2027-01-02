import { buildConfirmActionBody } from '../components/assistant/confirmTargets';
import type {
  ActionConfirmCard,
  AssistantChatMessage,
  AssistantChatRequest,
  AssistantConfig,
  AssistantMemoryItem,
  AssistantSessionSummary,
  AssistantUserProfile,
  CatalogRefreshRequest,
  CatalogRefreshResult,
  CreateAssistantMemoryRequest,
  CreateModelProviderRequest,
  DeepLinkCard,
  DraftReplyRequest,
  DraftReplyResponse,
  JsonValue,
  ModelListResponse,
  ModelProtocol,
  ModelProvider,
  ModelTestResult,
  ProviderCatalog,
  UpdateAssistantMemoryRequest,
  UpdateAssistantSessionRequest,
  UpdateAssistantUserProfileRequest,
} from '../types';
import {
  ApiError,
  del,
  get,
  getEndpoint,
  getSessionSignal,
  MODEL_TIMEOUT,
  notifyUnauthorized,
  patch,
  post,
  put,
  seg,
  STATUS_TEXT,
} from './http';

export interface DiscoverModelsRequest {
  id?: string | null;
  protocol: ModelProtocol;
  base_url: string;
  api_key?: string | null;
}

export interface AssistantImageInputPayload {
  data_url: string;
  mime_type?: string;
  name?: string;
}

export interface AssistantTranscribeRequest {
  audio_base64: string;
  mime_type: string;
  filename?: string;
  language?: string;
  provider_id?: string | null;
  model?: string | null;
}

export interface AssistantTranscribeResponse {
  text: string;
  provider_id: string;
  model: string;
}

export type AssistantChatPayload = AssistantChatRequest & {
  images?: AssistantImageInputPayload[];
};

export type AssistantStreamEvent =
  | { type: 'thinking_delta'; delta: string }
  | { type: 'content_delta'; delta: string }
  | { type: 'tool_start'; name: string; label?: string | null; input_summary?: string | null }
  | {
      type: 'tool_done';
      name: string;
      ok?: boolean;
      label?: string | null;
      status?: string | null;
      summary?: string | null;
      input_summary?: string | null;
      output_summary?: string | null;
      duration_ms?: number | null;
      error?: string | null;
    }
  | { type: 'confirm_card'; card: ActionConfirmCard }
  | {
      type: 'done';
      session_id?: string | null;
      user_message_id?: string | null;
      message?: AssistantChatMessage | null;
      deep_links?: DeepLinkCard[];
    }
  | { type: 'error'; error: string };

export function parseSseEvent(eventName: string, rawData: string): AssistantStreamEvent | null {
  const trimmed = rawData.trim();
  if (!trimmed || trimmed === '[DONE]') return null;
  let obj: Record<string, unknown>;
  try {
    const parsed = JSON.parse(trimmed) as unknown;
    if (parsed === null || typeof parsed !== 'object' || Array.isArray(parsed)) return null;
    obj = parsed as Record<string, unknown>;
  } catch {
    return null;
  }
  const type = typeof obj.type === 'string' && obj.type ? obj.type : eventName;
  const pickText = (...keys: string[]) => {
    for (const k of keys) if (typeof obj[k] === 'string') return obj[k] as string;
    return '';
  };
  switch (type) {
    case 'thinking_delta':
      return { type, delta: pickText('delta', 'text', 'content', 'thinking') };
    case 'content_delta':
      return { type, delta: pickText('delta', 'text', 'content') };
    case 'tool_start':
      return {
        type,
        name: pickText('name', 'tool', 'tool_name', 'id'),
        label: typeof obj.label === 'string' ? obj.label : typeof obj.title === 'string' ? obj.title : null,
        input_summary: typeof obj.input_summary === 'string' ? obj.input_summary : null,
      };
    case 'tool_done':
      return {
        type,
        name: pickText('name', 'tool', 'tool_name', 'id'),
        ok: typeof obj.ok === 'boolean' ? obj.ok : undefined,
        label: typeof obj.label === 'string' ? obj.label : typeof obj.title === 'string' ? obj.title : null,
        status: typeof obj.status === 'string' ? obj.status : null,
        summary: typeof obj.summary === 'string' ? obj.summary : null,
        input_summary: typeof obj.input_summary === 'string' ? obj.input_summary : null,
        output_summary: typeof obj.output_summary === 'string' ? obj.output_summary : null,
        duration_ms:
          typeof obj.duration_ms === 'number' && Number.isFinite(obj.duration_ms) ? obj.duration_ms : null,
        error: typeof obj.error === 'string' ? obj.error : null,
      };
    case 'confirm_card': {
      const card = (obj.card && typeof obj.card === 'object' ? obj.card : obj) as ActionConfirmCard;
      return typeof card?.token === 'string' ? { type, card } : null;
    }
    case 'done':
      return {
        type,
        session_id: typeof obj.session_id === 'string' ? obj.session_id : null,
        user_message_id: typeof obj.user_message_id === 'string' ? obj.user_message_id : null,
        message:
          obj.message && typeof obj.message === 'object' && !Array.isArray(obj.message)
            ? (obj.message as AssistantChatMessage)
            : null,
        deep_links: Array.isArray(obj.deep_links) ? (obj.deep_links as DeepLinkCard[]) : undefined,
      };
    case 'error':
      return { type, error: pickText('error', 'message') || '助手回复时出错' };
    default:
      return null;
  }
}

export async function streamAssistantSse(
  path: string,
  body: unknown,
  onEvent: (event: AssistantStreamEvent) => void,
  signal?: AbortSignal,
): Promise<'streamed' | 'fallback'> {
  const target = getEndpoint();
  const owner = getSessionSignal();
  const abort = new AbortController();
  let timedOut = false;
  const cancel = () => abort.abort();
  let timer: ReturnType<typeof setTimeout> | null = null;
  const bumpTimer = () => {
    if (timer) clearTimeout(timer);
    timer = setTimeout(() => {
      timedOut = true;
      cancel();
    }, MODEL_TIMEOUT);
  };
  const cleanup = () => {
    if (timer) {
      clearTimeout(timer);
      timer = null;
    }
    owner.removeEventListener('abort', cancel);
    signal?.removeEventListener('abort', cancel);
  };
  bumpTimer();
  owner.addEventListener('abort', cancel);
  signal?.addEventListener('abort', cancel);
  if (signal?.aborted) abort.abort();

  const headers: Record<string, string> = {
    Accept: 'text/event-stream',
    'Cache-Control': 'no-cache',
    'Content-Type': 'application/json',
  };
  if (target.token) headers.Authorization = `Bearer ${target.token}`;

  let response: Response;
  try {
    response = await fetch(`${target.baseUrl}${path}`, {
      method: 'POST',
      headers,
      body: JSON.stringify(body),
      signal: abort.signal,
    });
  } catch {
    cleanup();
    if (owner.aborted) throw new ApiError('连接已经切换', 'cancelled', 0);
    throw timedOut
      ? new ApiError('等待太久没有回应，请重试', 'timeout', 0)
      : new ApiError('连接不上服务，请检查网络或「设置 › 外观与连接」', 'network', 0);
  }

  if (response.status === 404) {
    cleanup();
    return 'fallback';
  }
  if (!response.ok) {
    let message = STATUS_TEXT[response.status] ?? `服务暂时出错（${response.status}）`;
    let code = 'http_error';
    try {
      const payload = (await response.json()) as Record<string, unknown>;
      if (typeof payload?.error === 'string') message = payload.error;
      if (typeof payload?.code === 'string') code = payload.code;
    } catch {
      // 沿用默认文案
    }
    cleanup();
    if (response.status === 401) notifyUnauthorized();
    throw new ApiError(message, code, response.status);
  }

  const contentType = response.headers.get('content-type') ?? '';
  if (!contentType.includes('text/event-stream') || !response.body) {
    cleanup();
    return 'fallback';
  }

  const reader = response.body.getReader();
  const decoder = new TextDecoder();
  let buffer = '';
  const flushFrame = (frame: string) => {
    let eventName = '';
    const dataLines: string[] = [];
    for (const line of frame.split('\n')) {
      if (!line || line.startsWith(':')) continue;
      if (line.startsWith('event:')) eventName = line.slice(6).trim();
      else if (line.startsWith('data:')) dataLines.push(line.slice(5).replace(/^ /, ''));
    }
    if (!dataLines.length) return;
    const ev = parseSseEvent(eventName, dataLines.join('\n'));
    if (ev) onEvent(ev);
  };

  try {
    while (true) {
      const { value, done } = await reader.read();
      if (done) break;
      bumpTimer();
      if (owner.aborted) throw new ApiError('连接已经切换', 'cancelled', 0);
      buffer = (buffer + decoder.decode(value, { stream: true })).replace(/\r\n/g, '\n');
      let sep = buffer.indexOf('\n\n');
      while (sep !== -1) {
        flushFrame(buffer.slice(0, sep));
        buffer = buffer.slice(sep + 2);
        sep = buffer.indexOf('\n\n');
      }
    }
    buffer = (buffer + decoder.decode()).replace(/\r\n/g, '\n');
    if (buffer.trim()) flushFrame(buffer);
    return 'streamed';
  } catch (error) {
    if (error instanceof ApiError) throw error;
    if (owner.aborted || signal?.aborted) throw new ApiError('请求已取消', 'cancelled', 0);
    throw timedOut
      ? new ApiError('等待太久没有回应，请重试', 'timeout', 0)
      : new ApiError('连接中断，请重试', 'network', 0);
  } finally {
    cleanup();
  }
}

async function streamAssistantChat(
  body: AssistantChatPayload,
  onEvent: (event: AssistantStreamEvent) => void,
  signal?: AbortSignal,
): Promise<'streamed' | 'fallback'> {
  return streamAssistantSse('/api/assistant/chat/stream', body, onEvent, signal);
}

export const assistantApi = {
  modelCatalog: () => get<ProviderCatalog>('/api/models/catalog'),
  refreshModelCatalog: (req?: CatalogRefreshRequest) =>
    post<CatalogRefreshResult>('/api/models/catalog/refresh', req ?? {}, MODEL_TIMEOUT),
  providers: () => get<ModelProvider[]>('/api/models/providers'),
  discoverModels: (body: DiscoverModelsRequest) =>
    post<ModelListResponse>('/api/providers/discover-models', body, 30_000),
  /** 密钥留空表示沿用已保存的 */
  createModelProvider: (body: CreateModelProviderRequest) =>
    post<ModelProvider>('/api/models/providers', body),
  updateModelProvider: (id: string, body: CreateModelProviderRequest) =>
    put<ModelProvider>(`/api/models/providers/${seg(id)}`, body),
  deleteProvider: (id: string) => del(`/api/models/providers/${seg(id)}`),
  testModelProvider: (id: string) =>
    post<ModelTestResult>(`/api/models/providers/${seg(id)}/test`, {}, MODEL_TIMEOUT),
  assistantConfig: () => get<AssistantConfig>('/api/assistant/config'),
  saveAssistantConfig: (body: AssistantConfig) => put<AssistantConfig>('/api/assistant/config', body),
  assistantSessions: (limit = 100) => get<AssistantSessionSummary[]>('/api/assistant/sessions', { limit }),
  renameAssistantSession: (sessionId: string, body: UpdateAssistantSessionRequest) =>
    patch<{ session_id: string; title: string }>(`/api/assistant/sessions/${seg(sessionId)}`, body),
  deleteAssistantSession: (sessionId: string) => del(`/api/assistant/sessions/${seg(sessionId)}`),
  assistantMessages: (sessionId: string) =>
    get<AssistantChatMessage[]>(`/api/assistant/sessions/${seg(sessionId)}/messages`),
  assistantMemories: () => get<AssistantMemoryItem[]>('/api/assistant/memories'),
  createAssistantMemory: (body: CreateAssistantMemoryRequest) =>
    post<AssistantMemoryItem>('/api/assistant/memories', body),
  updateAssistantMemory: (id: string, body: UpdateAssistantMemoryRequest) =>
    patch<AssistantMemoryItem>(`/api/assistant/memories/${seg(id)}`, body),
  deleteAssistantMemory: (id: string) => del(`/api/assistant/memories/${seg(id)}`),
  assistantProfile: () => get<AssistantUserProfile>('/api/assistant/profile'),
  saveAssistantProfile: (body: UpdateAssistantUserProfileRequest) =>
    put<AssistantUserProfile>('/api/assistant/profile', body),
  rebuildAssistantProfile: () =>
    post<AssistantUserProfile>('/api/assistant/profile/rebuild', {}, MODEL_TIMEOUT),
  chat: (body: AssistantChatPayload) =>
    post<AssistantChatMessage>('/api/assistant/chat', body, MODEL_TIMEOUT),
  chatStream: streamAssistantChat,
  answerCard: async (
    token: string,
    approve: boolean,
    excludedTargets?: string[],
  ): Promise<{ ok: boolean; result: JsonValue }> => {
    const r = await post<{ ok?: boolean; executed?: boolean; result?: JsonValue }>(
      `/api/assistant/confirm/${seg(token)}`,
      buildConfirmActionBody(approve, excludedTargets),
      120_000,
    );
    // 执行回执里单独标了失败的，不能当成功报
    const result = r.result ?? null;
    const failed = typeof result === 'object' && result !== null && !Array.isArray(result) && result.ok === false;
    return { ok: (r.ok ?? r.executed ?? !approve) && !failed, result };
  },
  draftReply: (req: DraftReplyRequest) =>
    post<DraftReplyResponse>('/api/assistant/draft-reply', req, MODEL_TIMEOUT),
  transcribeAudio: (body: AssistantTranscribeRequest) =>
    post<AssistantTranscribeResponse>('/api/assistant/transcribe', body, MODEL_TIMEOUT),
};
