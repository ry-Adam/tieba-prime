import os from 'node:os';
import path from 'node:path';
import type { CoreFailureCategory, CoreLifecycleStatus } from '../shared/types';

export const MAX_DIAGNOSTIC_LOG_LINES = 200;
export const MAX_DIAGNOSTIC_BYTES = 2 * 1024 * 1024; // 2 MiB

export const DIAGNOSTIC_PRIVACY_NOTE =
  '导出内容已自动隐藏账号登录凭据与密钥，但仍可能包含贴吧昵称与吧名。';

const PLACEHOLDER_SESSION = '[已脱敏_会话凭据]';
const PLACEHOLDER_INTERNAL_TOKEN = '[已脱敏_内部令牌]';
const PLACEHOLDER_HEADER = '[已脱敏_请求头]';
const PLACEHOLDER_SECRET = '[已脱敏_密钥]';
const PLACEHOLDER_HOME = '<USER_HOME>';

const SENSITIVE_URL_QUERY_RE =
  /(?:^|&)(?:token|key|secret|sign|sendkey|send_key|apikey|api_key|access_token|refresh_token|bot_token|password|bduss|stoken|ptoken|bduss_bfess)=/i;

function escapeRegExp(literal: string): string {
  return literal.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

function redactUrls(input: string): string {
  return input.replace(
    /(?:https?|socks5h?|postgres(?:ql)?|rediss?|wss?):\/\/[^\s"'<>)\]]+/gi,
    (rawUrl) => {
    // Strip trailing punctuation often attached in logs
    let urlStr = rawUrl;
    let suffix = '';
    while (urlStr.length > 0 && /[.,;]$/.test(urlStr)) {
      suffix = urlStr.slice(-1) + suffix;
      urlStr = urlStr.slice(0, -1);
    }

    let parsed: URL;
    try {
      parsed = new URL(urlStr);
    } catch {
      return rawUrl;
    }

    const host = parsed.host.toLowerCase();
    const hasUserInfo = Boolean(parsed.username || parsed.password);
    const isServerChan =
      host === 'sctapi.ftqq.com' ||
      host === 'sc.ftqq.com' ||
      host.endsWith('.ftqq.com');
    const isTelegramBot =
      host === 'api.telegram.org' && /^\/bot[^/]+/i.test(parsed.pathname);
    const isBark =
      host === 'api.day.app' && parsed.pathname.split('/').filter(Boolean).length >= 1;
    const rawQuery = parsed.search.startsWith('?') ? parsed.search.slice(1) : '';
    const hasSensitiveQuery = rawQuery.length > 0 && SENSITIVE_URL_QUERY_RE.test(rawQuery);
    const hasCredentialedPath =
      /\/(?:webhook|hook|notify|push)\/[^/]{8,}/i.test(parsed.pathname);

    if (
      hasUserInfo ||
      isServerChan ||
      isTelegramBot ||
      isBark ||
      hasSensitiveQuery ||
      hasCredentialedPath
    ) {
      return `${parsed.protocol}//${parsed.host}/[已脱敏]${suffix}`;
    }
    return rawUrl;
  });
}

function redactHomePaths(input: string, extraHomes: string[] = []): string {
  let out = input;

  for (const home of extraHomes) {
    const trimmed = home.trim().replace(/[\\/]+$/, '');
    if (trimmed.length >= 4) {
      out = out.replace(new RegExp(escapeRegExp(trimmed), 'gi'), PLACEHOLDER_HOME);
    }
  }

  // Windows: C:\Users\<username>\ or C:/Users/<username>/
  out = out.replace(
    /[A-Za-z]:\\Users\\[^\\/:*?"<>|\s'"]+(?=\\|\b|$)/gi,
    `${PLACEHOLDER_HOME}`,
  );
  out = out.replace(
    /[A-Za-z]:\/Users\/[^\\/:*?"<>|\s'"]+(?=\/|\b|$)/gi,
    `${PLACEHOLDER_HOME}`,
  );

  // Linux: /home/<username>/
  out = out.replace(/\/home\/[^/\s'"\\:]+(?=\/|\b|$)/g, PLACEHOLDER_HOME);

  // macOS: /Users/<username>/
  out = out.replace(/\/Users\/[^/\s'"\\:]+(?=\/|\b|$)/g, PLACEHOLDER_HOME);

  return out;
}

/**
 * 统一诊断脱敏函数（对齐 Role 03 安全底线）：
 * 擦除贴吧会话凭据、内部环境变量令牌、HTTP 认证请求头、外部模型/服务密钥、
 * 含凭据 Webhook/URL 以及操作系统用户主目录名。
 */
export function redactDiagnosticText(
  text: string,
  runtimeSecrets: Array<string | null | undefined> = [],
): string {
  if (!text) return '';
  let result = text;

  // 1. 精确替换运行时已知敏感密钥（按长度降序，避免短串误截长串）
  const sortedSecrets = Array.from(
    new Set(
      runtimeSecrets
        .filter((s): s is string => typeof s === 'string' && s.trim().length >= 6)
        .map((s) => s.trim()),
    ),
  ).sort((a, b) => b.length - a.length);
  for (const secret of sortedSecrets) {
    result = result.split(secret).join(PLACEHOLDER_INTERNAL_TOKEN);
  }

  // 2. 含凭据 Webhook / URL（在键值替换前执行，避免仅替换参数而泄露路径密钥）
  result = redactUrls(result);

  // 3. HTTP 认证头（逐行处理，支持 Header: value 或 JSON 键）
  result = result.replace(
    /(["']?)(Authorization|Proxy-Authorization|Cookie|Set-Cookie|X-API-Key|X-Tieba-Desktop-Bridge-Secret|X-Desktop-Bridge-Secret)\1\s*[:=]\s*(?:"([^"\\]*(?:\\.[^"\\]*)*)"|'([^'\\]*(?:\\.[^'\\]*)*)'|([^\r\n]+))/gi,
    (_m, q: string, key: string) =>
      q ? `${q}${key}${q}: "${PLACEHOLDER_HEADER}"` : `${key}: ${PLACEHOLDER_HEADER}`,
  );

  // 3b. 独立裸 Bearer 令牌兜底（未携带 Authorization: 前缀的日志片段）
  result = result.replace(/\bBearer\s+[A-Za-z0-9._~+/=-]{8,}/gi, `Bearer ${PLACEHOLDER_HEADER}`);

  // 4. 贴吧会话凭据（支持 = / : / JSON / URL 编码 %3D）
  result = result.replace(
    /(["']?)(BDUSS_BFESS|BDUSS|STOKEN|PTOKEN)\1\s*(?:%3D|[:=])\s*(?:"[^"]*"|'[^']*'|[^\s;,&"'}\]\\]+)/gi,
    (_m, q: string, key: string) =>
      q ? `${q}${key}${q}: "${PLACEHOLDER_SESSION}"` : `${key}=${PLACEHOLDER_SESSION}`,
  );

  // 5. 应用内部环境变量与令牌（全部 TIEBA_PRIME_* 敏感键值）
  result = result.replace(
    /(["']?)(TIEBA_PRIME_(?:LOCAL_TOKEN|MASTER_KEY|DESKTOP_BRIDGE_SECRET|ADMIN_PASSWORD|DEV_SERVER_TOKEN|TEST_ALLOWED_FIDS|TEST_ALLOWED_TARGETS|[A-Z0-9_]*(?:TOKEN|SECRET|KEY|PASSWORD|COOKIE)))\1\s*(?:%3D|[:=])\s*(?:"[^"]*"|'[^']*'|[^\s;,&"'}\]]+)/gi,
    (_m, q: string, key: string) =>
      q
        ? `${q}${key}${q}: "${PLACEHOLDER_INTERNAL_TOKEN}"`
        : `${key}=${PLACEHOLDER_INTERNAL_TOKEN}`,
  );

  // 6. 外部服务与模型凭据键值对
  result = result.replace(
    /(["']?)\b(api_key|apikey|send_key|sendkey|bot_token|access_token|refresh_token|client_secret|password|private_key)\b\1\s*(?:%3D|[:=])\s*(?:"[^"]*"|'[^']*'|[^\s;,&"'}\]]+)/gi,
    (_m, q: string, key: string) =>
      q ? `${q}${key}${q}: "${PLACEHOLDER_SECRET}"` : `${key}=${PLACEHOLDER_SECRET}`,
  );

  // 7. 常见模型服务商密钥前缀（sk-* / AIza* / PEM 私钥块）
  result = result.replace(
    /-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----[\s\S]*?-----END [A-Z0-9 ]*PRIVATE KEY-----/g,
    PLACEHOLDER_SECRET,
  );
  result = result.replace(/\bsk-(?:proj-|ant-|or-)?[A-Za-z0-9_-]{8,}\b/g, PLACEHOLDER_SECRET);
  result = result.replace(/\bAIza[0-9A-Za-z_-]{10,}\b/g, PLACEHOLDER_SECRET);

  // 8. 个人隐私路径（替换为 <USER_HOME>）
  const extraHomes: string[] = [];
  if (process.env.HOME) extraHomes.push(process.env.HOME);
  if (process.env.USERPROFILE) extraHomes.push(process.env.USERPROFILE);
  try {
    const sysHome = os.homedir();
    if (sysHome) extraHomes.push(sysHome);
  } catch {
    // ignore homedir lookup errors
  }
  result = redactHomePaths(result, extraHomes);

  return result;
}

export class DiagnosticLogRingBuffer {
  private readonly maxLines: number;
  private readonly maxBytes: number;
  private readonly lines: string[] = [];
  private totalBytes = 0;

  constructor(
    maxLines = MAX_DIAGNOSTIC_LOG_LINES,
    maxBytes = MAX_DIAGNOSTIC_BYTES,
  ) {
    this.maxLines = Math.max(1, maxLines);
    this.maxBytes = Math.max(1024, maxBytes);
  }

  push(
    source: string,
    rawText: string,
    runtimeSecrets: Array<string | null | undefined> = [],
  ): void {
    const safeSource = source.replace(/[^\w.-]/g, '').slice(0, 24) || 'app';
    const split = rawText.split(/\r?\n/);
    const timestamp = new Date().toISOString();

    for (const part of split) {
      const trimmed = part.trim();
      if (!trimmed) continue;
      const redacted = redactDiagnosticText(trimmed, runtimeSecrets);
      const entry = `${timestamp} [${safeSource}] ${redacted}`;
      const cappedEntry =
        Buffer.byteLength(entry, 'utf8') > 8192
          ? `${Buffer.from(entry, 'utf8').subarray(0, 8192).toString('utf8')}…[截断]`
          : entry;
      const bytes = Buffer.byteLength(cappedEntry, 'utf8') + 1;

      this.lines.push(cappedEntry);
      this.totalBytes += bytes;

      while (
        this.lines.length > this.maxLines ||
        this.totalBytes > this.maxBytes
      ) {
        const dropped = this.lines.shift();
        if (!dropped) break;
        this.totalBytes -= Buffer.byteLength(dropped, 'utf8') + 1;
      }
    }
  }

  getLines(): string[] {
    return [...this.lines];
  }

  clear(): void {
    this.lines.length = 0;
    this.totalBytes = 0;
  }
}

export interface DiagnosticBundleInput {
  appVersion: string;
  platform: string;
  arch: string;
  electronVersion?: string;
  nodeVersion?: string;
  scaleFactor?: number;
  coreStatus: CoreLifecycleStatus;
  failureCategory?: CoreFailureCategory | null;
  health?: Record<string, unknown> | null;
  logs: string[];
  runtimeSecrets?: Array<string | null | undefined>;
}

function sanitizeJsonValue(
  value: unknown,
  runtimeSecrets: Array<string | null | undefined>,
): unknown {
  if (typeof value === 'string') {
    return redactDiagnosticText(value, runtimeSecrets);
  }
  if (Array.isArray(value)) {
    return value.map((item) => sanitizeJsonValue(item, runtimeSecrets));
  }
  if (value && typeof value === 'object') {
    const out: Record<string, unknown> = {};
    for (const [k, v] of Object.entries(value)) {
      if (
        /^(bduss|stoken|bduss_bfess|ptoken|cookie|authorization|proxy[-_]?authorization|token|secret|password|api_?key|send_?key|master_?key|bridge_?secret|x[-_]?tieba[-_]?desktop[-_]?bridge[-_]?secret|x[-_]?desktop[-_]?bridge[-_]?secret)$/i.test(
          k,
        )
      ) {
        out[k] = PLACEHOLDER_SECRET;
      } else {
        out[k] = sanitizeJsonValue(v, runtimeSecrets);
      }
    }
    return out;
  }
  return value;
}

/**
 * 构建脱敏诊断包内容（严格 ≤ 2 MiB）。
 */
export function buildDiagnosticBundle(input: DiagnosticBundleInput): string {
  const secrets = input.runtimeSecrets ?? [];
  const rawLogs = input.logs.slice(-MAX_DIAGNOSTIC_LOG_LINES);
  const sanitizedLogs = rawLogs.map((line) => redactDiagnosticText(line, secrets));
  const sanitizedHealth = input.health
    ? (sanitizeJsonValue(input.health, secrets) as Record<string, unknown>)
    : null;

  const payload = {
    generatedAt: new Date().toISOString(),
    appVersion: input.appVersion,
    platform: input.platform,
    arch: input.arch,
    electronVersion: input.electronVersion ?? process.versions.electron ?? 'unknown',
    nodeVersion: input.nodeVersion ?? process.versions.node ?? 'unknown',
    scaleFactor:
      typeof input.scaleFactor === 'number' && Number.isFinite(input.scaleFactor)
        ? input.scaleFactor
        : 1,
    coreStatus: input.coreStatus,
    failureCategory: input.failureCategory ?? null,
    health: sanitizedHealth,
    recentLogs: sanitizedLogs,
    note: DIAGNOSTIC_PRIVACY_NOTE,
  };

  let serialized = redactDiagnosticText(JSON.stringify(payload, null, 2), secrets);

  // Enforce strict <= 2 MiB cap by dropping oldest log lines first
  while (
    Buffer.byteLength(serialized, 'utf8') > MAX_DIAGNOSTIC_BYTES &&
    payload.recentLogs.length > 0
  ) {
    payload.recentLogs.shift();
    serialized = redactDiagnosticText(JSON.stringify(payload, null, 2), secrets);
  }

  if (Buffer.byteLength(serialized, 'utf8') > MAX_DIAGNOSTIC_BYTES) {
    // Extreme fallback: drop health payload
    payload.health = null;
    payload.recentLogs = [];
    serialized = redactDiagnosticText(JSON.stringify(payload, null, 2), secrets);
  }

  return serialized;
}

export function buildDefaultDiagnosticFilename(now = new Date()): string {
  const pad = (n: number) => String(n).padStart(2, '0');
  const stamp = [
    now.getFullYear(),
    pad(now.getMonth() + 1),
    pad(now.getDate()),
    '-',
    pad(now.getHours()),
    pad(now.getMinutes()),
    pad(now.getSeconds()),
  ].join('');
  return `tieba-prime-diagnostics-${stamp}.json`;
}

export function formatDiagnosticExportSuccessMessage(filePath: string): string {
  const base = path.basename(filePath);
  return `已导出 ${base}，内容不含任何账号凭据`;
}
