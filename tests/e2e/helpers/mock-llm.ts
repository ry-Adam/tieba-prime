import http from 'node:http';
import type { AddressInfo } from 'node:net';

export interface MockLlmToolCall {
  id: string;
  name: string;
  arguments: Record<string, unknown>;
}

export interface MockLlmMessage {
  role: string;
  content?: unknown;
  tool_calls?: Array<{
    id?: string;
    type?: string;
    function?: { name?: string; arguments?: string };
  }>;
  tool_call_id?: string;
}

export interface MockLlmChatRequestBody {
  model?: string;
  messages?: MockLlmMessage[];
  tools?: Array<{ type?: string; function?: { name?: string } }>;
  stream?: boolean;
  temperature?: number;
  max_tokens?: number;
  [key: string]: unknown;
}

export interface MockLlmRecordedRequest {
  seq: number;
  method: string;
  url: string;
  headers: Record<string, string | string[] | undefined>;
  rawBody: string;
  jsonBody: MockLlmChatRequestBody | null;
}

export type MockLlmReply =
  | { kind: 'text'; text: string; chunks?: string[] }
  | { kind: 'tool_calls'; calls: MockLlmToolCall[]; text?: string }
  | { kind: 'error'; status: number; message: string };

export type MockLlmChatHandler = (
  body: MockLlmChatRequestBody,
  req: MockLlmRecordedRequest,
) => MockLlmReply | null | undefined;

export interface MockLlmServer {
  url: string;
  baseUrl: string;
  port: number;
  modelId: string;
  apiKey: string;
  requests: MockLlmRecordedRequest[];
  chatRequests: () => MockLlmRecordedRequest[];
  clearRequests: () => void;
  setHandler: (handler: MockLlmChatHandler | null) => void;
  /** 断言所有收到的请求头与请求体均未泄露 BDUSS / STOKEN / local_token 或指定密钥 */
  assertNoSecretsLeaked: (extraSecrets?: string[]) => void;
  close: () => Promise<void>;
}

function messageText(content: unknown): string {
  if (typeof content === 'string') return content;
  if (Array.isArray(content)) {
    return content
      .map((part) => {
        if (typeof part === 'string') return part;
        if (part && typeof part === 'object' && 'text' in part) {
          return String((part as { text?: unknown }).text ?? '');
        }
        return '';
      })
      .join('\n');
  }
  return '';
}

export function getLastUserText(body: MockLlmChatRequestBody): string {
  const msgs = body.messages ?? [];
  for (let i = msgs.length - 1; i >= 0; i -= 1) {
    if (msgs[i].role === 'user') return messageText(msgs[i].content);
  }
  return '';
}

export function getToolResults(body: MockLlmChatRequestBody): MockLlmMessage[] {
  return (body.messages ?? []).filter((m) => m.role === 'tool');
}

function isMemoryExtractionPrompt(body: MockLlmChatRequestBody): boolean {
  if ((body.tools?.length ?? 0) > 0) return false;
  const all = (body.messages ?? []).map((m) => messageText(m.content)).join('\n');
  return all.includes('existing_memories') || all.includes('turn_user');
}

function isPatrolVerdictPrompt(body: MockLlmChatRequestBody): boolean {
  if ((body.tools?.length ?? 0) > 0) return false;
  const all = (body.messages ?? []).map((m) => messageText(m.content)).join('\n');
  return all.includes('suggested_action') && all.includes('violated');
}

function defaultReply(body: MockLlmChatRequestBody): MockLlmReply {
  if (isMemoryExtractionPrompt(body)) {
    return { kind: 'text', text: '{"memories":[]}' };
  }
  if (isPatrolVerdictPrompt(body)) {
    const all = (body.messages ?? []).map((m) => messageText(m.content)).join('\n');
    const isAd = /兼职|日结|进群|加微信|刷单|代练|联系方式/.test(all);
    return {
      kind: 'text',
      text: JSON.stringify(
        isAd
          ? {
              violated: true,
              category: 'spam_ad',
              confidence: 0.91,
              suggested_action: 'review',
              reason: '命中疑似兼职引流广告关键词（本地 Mock LLM 判定）',
            }
          : {
              violated: false,
              category: 'normal',
              confidence: 0.95,
              suggested_action: 'none',
              reason: '正常社区讨论（本地 Mock LLM 判定）',
            },
      ),
    };
  }
  return { kind: 'text', text: 'OK' };
}

function writeJson(res: http.ServerResponse, status: number, payload: unknown): void {
  const data = JSON.stringify(payload);
  res.writeHead(status, {
    'content-type': 'application/json; charset=utf-8',
    'content-length': Buffer.byteLength(data),
  });
  res.end(data);
}

function writeSseChunk(res: http.ServerResponse, payload: unknown): void {
  res.write(`data: ${JSON.stringify(payload)}\n\n`);
}

function writeStreamReply(res: http.ServerResponse, modelId: string, reply: MockLlmReply): void {
  res.writeHead(200, {
    'content-type': 'text/event-stream; charset=utf-8',
    'cache-control': 'no-cache',
    connection: 'keep-alive',
  });
  const baseId = `chatcmpl-mock-${Date.now()}`;

  if (reply.kind === 'tool_calls') {
    if (reply.text) {
      writeSseChunk(res, {
        id: baseId,
        object: 'chat.completion.chunk',
        model: modelId,
        choices: [{ index: 0, delta: { role: 'assistant', content: reply.text }, finish_reason: null }],
      });
    }
    const toolDeltas = reply.calls.map((call, index) => ({
      index,
      id: call.id,
      type: 'function',
      function: {
        name: call.name,
        arguments: JSON.stringify(call.arguments),
      },
    }));
    writeSseChunk(res, {
      id: baseId,
      object: 'chat.completion.chunk',
      model: modelId,
      choices: [{ index: 0, delta: { role: 'assistant', tool_calls: toolDeltas }, finish_reason: null }],
    });
    writeSseChunk(res, {
      id: baseId,
      object: 'chat.completion.chunk',
      model: modelId,
      choices: [{ index: 0, delta: {}, finish_reason: 'tool_calls' }],
      usage: { prompt_tokens: 42, completion_tokens: 18, total_tokens: 60 },
    });
    res.write('data: [DONE]\n\n');
    res.end();
    return;
  }

  if (reply.kind === 'text') {
    const pieces = reply.chunks && reply.chunks.length > 0 ? reply.chunks : [reply.text];
    pieces.forEach((piece, idx) => {
      writeSseChunk(res, {
        id: baseId,
        object: 'chat.completion.chunk',
        model: modelId,
        choices: [
          {
            index: 0,
            delta: idx === 0 ? { role: 'assistant', content: piece } : { content: piece },
            finish_reason: null,
          },
        ],
      });
    });
    writeSseChunk(res, {
      id: baseId,
      object: 'chat.completion.chunk',
      model: modelId,
      choices: [{ index: 0, delta: {}, finish_reason: 'stop' }],
      usage: { prompt_tokens: 48, completion_tokens: 24, total_tokens: 72 },
    });
    res.write('data: [DONE]\n\n');
    res.end();
    return;
  }

  res.write('data: [DONE]\n\n');
  res.end();
}

function writeNonStreamReply(res: http.ServerResponse, modelId: string, reply: MockLlmReply): void {
  if (reply.kind === 'error') {
    writeJson(res, reply.status, { error: { message: reply.message, type: 'mock_error' } });
    return;
  }
  const baseId = `chatcmpl-mock-${Date.now()}`;
  if (reply.kind === 'tool_calls') {
    writeJson(res, 200, {
      id: baseId,
      object: 'chat.completion',
      model: modelId,
      choices: [
        {
          index: 0,
          message: {
            role: 'assistant',
            content: reply.text ?? null,
            tool_calls: reply.calls.map((call) => ({
              id: call.id,
              type: 'function',
              function: {
                name: call.name,
                arguments: JSON.stringify(call.arguments),
              },
            })),
          },
          finish_reason: 'tool_calls',
        },
      ],
      usage: { prompt_tokens: 42, completion_tokens: 18, total_tokens: 60 },
    });
    return;
  }
  writeJson(res, 200, {
    id: baseId,
    object: 'chat.completion',
    model: modelId,
    choices: [
      {
        index: 0,
        message: { role: 'assistant', content: reply.text },
        finish_reason: 'stop',
      },
    ],
    usage: { prompt_tokens: 48, completion_tokens: 24, total_tokens: 72 },
  });
}

/**
 * 启动一个完全本地、确定性的 OpenAI 兼容 Mock LLM 服务（监听 `127.0.0.1` 随机端口），
 * 同时支持流式 SSE 增量输出、tool_calls 调用与非流式 JSON 响应，并记录全部请求供密钥泄露审计。
 */
export async function startMockLlmServer(options?: {
  modelId?: string;
  apiKey?: string;
  onChat?: MockLlmChatHandler;
}): Promise<MockLlmServer> {
  const modelId = options?.modelId ?? 'mock-assistant-1';
  const apiKey = options?.apiKey ?? 'sk-mock-local-key';
  let customHandler: MockLlmChatHandler | null = options?.onChat ?? null;
  let seq = 0;
  const requests: MockLlmRecordedRequest[] = [];

  const server = http.createServer((req, res) => {
    const chunks: Buffer[] = [];
    req.on('data', (chunk: Buffer) => chunks.push(chunk));
    req.on('end', () => {
      const rawBody = Buffer.concat(chunks).toString('utf8');
      let jsonBody: MockLlmChatRequestBody | null = null;
      if (rawBody.trim()) {
        try {
          jsonBody = JSON.parse(rawBody) as MockLlmChatRequestBody;
        } catch {
          jsonBody = null;
        }
      }
      seq += 1;
      const recorded: MockLlmRecordedRequest = {
        seq,
        method: req.method ?? 'GET',
        url: req.url ?? '/',
        headers: { ...req.headers },
        rawBody,
        jsonBody,
      };
      requests.push(recorded);

      const pathname = (req.url ?? '/').split('?')[0];
      if (req.method === 'GET' && (pathname === '/v1/models' || pathname === '/models')) {
        writeJson(res, 200, {
          object: 'list',
          data: [
            {
              id: modelId,
              object: 'model',
              owned_by: 'local-mock',
            },
          ],
        });
        return;
      }

      if (req.method === 'POST' && (pathname === '/v1/chat/completions' || pathname === '/chat/completions')) {
        const body = jsonBody ?? {};
        const handled = customHandler ? customHandler(body, recorded) : null;
        const reply = handled ?? defaultReply(body);
        if (reply.kind === 'error') {
          writeJson(res, reply.status, { error: { message: reply.message, type: 'mock_error' } });
          return;
        }
        if (body.stream) {
          writeStreamReply(res, modelId, reply);
        } else {
          writeNonStreamReply(res, modelId, reply);
        }
        return;
      }

      writeJson(res, 404, { error: { message: `Unhandled mock-llm route: ${req.method} ${pathname}` } });
    });
  });

  await new Promise<void>((resolve, reject) => {
    server.once('error', reject);
    server.listen(0, '127.0.0.1', () => {
      server.removeListener('error', reject);
      resolve();
    });
  });

  const addr = server.address() as AddressInfo;
  const url = `http://127.0.0.1:${addr.port}`;
  const baseUrl = `${url}/v1`;

  return {
    url,
    baseUrl,
    port: addr.port,
    modelId,
    apiKey,
    requests,
    chatRequests: () =>
      requests.filter((r) => r.method === 'POST' && r.url.split('?')[0].endsWith('/chat/completions')),
    clearRequests: () => {
      requests.length = 0;
    },
    setHandler: (handler) => {
      customHandler = handler;
    },
    assertNoSecretsLeaked: (extraSecrets = []) => {
      const forbiddenNeedles = ['bduss', 'stoken', 'local_token', ...extraSecrets.filter(Boolean).map((s) => s.toLowerCase())];
      for (const req of requests) {
        const headerBlob = JSON.stringify(req.headers).toLowerCase();
        const bodyBlob = req.rawBody.toLowerCase();
        for (const needle of forbiddenNeedles) {
          if (headerBlob.includes(needle)) {
            throw new Error(`Mock LLM request #${req.seq} (${req.method} ${req.url}) header leaked secret token "${needle}"`);
          }
          if (bodyBlob.includes(needle)) {
            throw new Error(`Mock LLM request #${req.seq} (${req.method} ${req.url}) body leaked secret token "${needle}"`);
          }
        }
      }
    },
    close: () =>
      new Promise<void>((resolve) => {
        server.close(() => resolve());
      }),
  };
}
