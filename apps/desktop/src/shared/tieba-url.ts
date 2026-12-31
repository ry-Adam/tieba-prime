import crypto from 'node:crypto';
import type { ParsedTiebaLink } from './types';

export const TIEBA_HOME_URL = 'https://tieba.baidu.com/';
export const TIEBA_PCMSG_URL = 'https://tieba.baidu.com/im/pcmsg';
export const TIEBA_LOGIN_URL =
  'https://passport.baidu.com/v2/?login&tpl=tb&u=https%3A%2F%2Ftieba.baidu.com%2F';

export const ALLOWED_EMBEDDED_BAIDU_HOSTS: ReadonlySet<string> = new Set([
  'tieba.baidu.com',
  'passport.baidu.com',
  'wappass.baidu.com',
  'im.baidu.com',
  'jump2.bdimg.com',
]);

export interface UnwrappedExternalUrl {
  targetUrl: string;
  host: string;
  unwrapped: boolean;
}

const MAX_JUMP_UNWRAP_DEPTH = 2;

function extractRedirectTarget(parsed: URL): string | null {
  const host = parsed.hostname.toLowerCase();
  const pathname = parsed.pathname.toLowerCase();
  const isTiebaJump =
    (host === 'jump2.bdimg.com' && pathname === '/safecheck/index') ||
    (host === 'tieba.baidu.com' && pathname === '/mo/q/checkurl') ||
    (host === 'tieba.baidu.com' && pathname === '/f/user/jump');
  if (!isTiebaJump) {
    return null;
  }
  const rawTarget = parsed.searchParams.get('url');
  if (rawTarget === null) return null;
  if (hasUnsafeUrlChars(rawTarget)) return rawTarget;
  const target = rawTarget.trim();
  return target.length > 0 ? target : null;
}

function hasUnsafeUrlChars(raw: string): boolean {
  return /[\x00-\x1f\x7f]/.test(raw) || raw.trimStart().startsWith('\\');
}

export function unwrapExternalUrl(rawUrl: string): UnwrappedExternalUrl | null {
  if (typeof rawUrl !== 'string') return null;
  if (hasUnsafeUrlChars(rawUrl)) return null;
  const current = rawUrl.trim();
  if (!current) return null;

  let parsed: URL;
  try {
    parsed = new URL(current);
  } catch {
    return null;
  }
  if (
    (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') ||
    parsed.username !== '' ||
    parsed.password !== ''
  ) {
    return null;
  }

  let unwrapped = false;
  for (let depth = 0; depth < MAX_JUMP_UNWRAP_DEPTH; depth += 1) {
    const next = extractRedirectTarget(parsed);
    if (!next) {
      return {
        targetUrl: parsed.toString(),
        host: parsed.hostname.toLowerCase(),
        unwrapped,
      };
    }
    const rawNext = next;
    if (hasUnsafeUrlChars(rawNext)) {
      return null;
    }
    const trimmedNext = rawNext.trim();
    if (!trimmedNext) {
      return null;
    }
    let nextParsed: URL;
    try {
      nextParsed = new URL(trimmedNext);
    } catch {
      return null;
    }
    if (
      (nextParsed.protocol !== 'http:' && nextParsed.protocol !== 'https:') ||
      nextParsed.username !== '' ||
      nextParsed.password !== ''
    ) {
      return null;
    }
    parsed = nextParsed;
    unwrapped = true;
  }

  if (extractRedirectTarget(parsed)) {
    return null;
  }

  return {
    targetUrl: parsed.toString(),
    host: parsed.hostname.toLowerCase(),
    unwrapped,
  };
}

export function isSafeHttpUrl(raw: string): boolean {
  if (typeof raw !== 'string') return false;
  if (hasUnsafeUrlChars(raw)) return false;
  const trimmed = raw.trim();
  if (!trimmed) return false;
  try {
    const parsed = new URL(trimmed);
    return (
      (parsed.protocol === 'http:' || parsed.protocol === 'https:') &&
      parsed.username === '' &&
      parsed.password === ''
    );
  } catch {
    return false;
  }
}

export function isAllowedEmbeddedBaiduHost(raw: string): boolean {
  if (typeof raw !== 'string') return false;
  if (hasUnsafeUrlChars(raw)) return false;
  const trimmed = raw.trim();
  if (!trimmed) return false;
  try {
    const parsed = new URL(trimmed);
    if (parsed.protocol !== 'https:') return false;
    if (parsed.username !== '' || parsed.password !== '') return false;
    return ALLOWED_EMBEDDED_BAIDU_HOSTS.has(parsed.hostname.toLowerCase());
  } catch {
    return false;
  }
}

export function isBaiduDomain(raw: string): boolean {
  if (!isSafeHttpUrl(raw)) return false;
  try {
    const host = new URL(raw.trim()).hostname.toLowerCase();
    return host === 'baidu.com' || host.endsWith('.baidu.com');
  } catch {
    return false;
  }
}

export function isBaiduCookieDomain(domain: string): boolean {
  if (typeof domain !== 'string') return false;
  const normalized = domain.trim().toLowerCase().replace(/^\.+/, '');
  return normalized === 'baidu.com' || normalized.endsWith('.baidu.com');
}

export function normalizeAccountKey(raw?: string): string {
  const trimmed = (raw ?? 'default').trim();
  if (!trimmed || trimmed.toLowerCase() === 'default') {
    return 'default';
  }
  // Keep already-safe lowercase ASCII keys unchanged for idempotency and backward compatibility.
  if (/^[a-z0-9_-]{1,64}$/.test(trimmed)) {
    return trimmed;
  }
  // Otherwise preserve a safe ASCII prefix and append a deterministic 12-hex SHA-256 suffix
  // computed from the original string so distinct CJK/symbol/long/mixed-case keys never collide.
  const digest = crypto.createHash('sha256').update(trimmed, 'utf8').digest('hex').slice(0, 12);
  const safePrefix = trimmed
    .toLowerCase()
    .replace(/[^a-z0-9_-]/g, '_')
    .replace(/_+/g, '_')
    .replace(/^_+|_+$/g, '')
    .slice(0, 48);
  return safePrefix.length > 0 ? `${safePrefix}_${digest}` : `acc_${digest}`;
}

export function parsePositiveInt(value: string | null | undefined): number | undefined {
  if (!value) return undefined;
  const trimmed = value.trim();
  if (!/^\d+$/.test(trimmed)) return undefined;
  const num = Number(trimmed);
  if (!Number.isSafeInteger(num) || num <= 0) return undefined;
  return num;
}

export function parseTiebaLink(raw: string): ParsedTiebaLink {
  const fallback: ParsedTiebaLink = { kind: 'other', url: raw };
  let parsed: URL;
  try {
    parsed = new URL(raw);
  } catch {
    return fallback;
  }

  const host = parsed.hostname.toLowerCase();
  if (host !== 'tieba.baidu.com' && !host.endsWith('.tieba.baidu.com')) {
    return fallback;
  }

  const path = parsed.pathname;

  // Thread URL: /p/<tid>?pid=<pid>#<pid>
  const threadMatch = path.match(/^\/p\/(\d+)/);
  if (threadMatch) {
    const tid = parsePositiveInt(threadMatch[1]);
    const pid =
      parsePositiveInt(parsed.searchParams.get('pid')) ??
      parsePositiveInt(parsed.hash.replace(/^#/, ''));
    return {
      kind: 'thread',
      url: raw,
      tid,
      pid,
    };
  }

  // User profile URL: /home/main?id=<portrait> or ?un=<userName>
  if (path.startsWith('/home/main') || path.startsWith('/i/')) {
    const portrait = parsed.searchParams.get('id')?.trim() || undefined;
    const userName = parsed.searchParams.get('un')?.trim() || undefined;
    if (portrait || userName) {
      return {
        kind: 'user',
        url: raw,
        portrait,
        userName,
      };
    }
  }

  // Forum URL: /f?kw=<fname> or /f?kz=<tid>
  if (path === '/f' || path === '/f/') {
    const kz = parsePositiveInt(parsed.searchParams.get('kz'));
    if (kz) {
      return {
        kind: 'thread',
        url: raw,
        tid: kz,
      };
    }
    const fname = parsed.searchParams.get('kw')?.trim() || undefined;
    const fid = parsePositiveInt(parsed.searchParams.get('fid'));
    if (fname || fid) {
      return {
        kind: 'forum',
        url: raw,
        fname,
        fid,
      };
    }
  }

  // Mobile-style thread URL: /mo/q/... with kz parameter
  const kzParam = parsePositiveInt(parsed.searchParams.get('kz'));
  if (kzParam) {
    return {
      kind: 'thread',
      url: raw,
      tid: kzParam,
      pid: parsePositiveInt(parsed.searchParams.get('pid')),
    };
  }

  return fallback;
}
