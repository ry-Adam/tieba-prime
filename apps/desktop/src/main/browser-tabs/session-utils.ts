import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import type { Session } from 'electron';
import {
  isAllowedEmbeddedBaiduHost,
  normalizeAccountKey,
  unwrapExternalUrl,
} from '../../shared/tieba-url';
import type { DesktopEvent } from '../../shared/types';
import {
  ALLOWED_SUBFRAME_HOSTS,
  EXTERNAL_URL_TOKEN_TTL_MS,
  MAX_PENDING_EXTERNAL_URLS,
  MISSING_ACCOUNT_KEY_ERROR,
  SENSITIVE_CREDENTIAL_KEYS,
  TRACE_LOGIN_ENV,
  type LoginTracePayload,
  type PersistedAccountSpaces,
} from './types';

export function partitionForAccount(accountKey: string): string {
  return `persist:tb-acc-${normalizeAccountKey(accountKey)}`;
}

export function isAllowedEmbeddedSubframeUrl(rawUrl: string): boolean {
  if (rawUrl === 'about:blank') return true;
  if (isAllowedEmbeddedBaiduHost(rawUrl)) return true;
  try {
    const parsed = new URL(rawUrl);
    if (parsed.protocol !== 'https:') return false;
    if (parsed.username !== '' || parsed.password !== '') return false;
    return ALLOWED_SUBFRAME_HOSTS.has(parsed.hostname.toLowerCase());
  } catch {
    return false;
  }
}

export function sanitizeDesktopUserAgent(rawUa: string): string {
  return rawUa
    .replace(/\s+Electron\/[^\s]+/gi, '')
    .replace(/\s+(?:@?tieba[-_]?prime(?:[-_]?desktop)?)\/[^\s]+/gi, '')
    .replace(/\s{2,}/g, ' ')
    .trim();
}

export function isTiebaHostUrl(rawUrl: string): boolean {
  try {
    const parsed = new URL(rawUrl);
    const host = parsed.hostname.toLowerCase();
    return host === 'tieba.baidu.com' || host.endsWith('.tieba.baidu.com');
  } catch {
    return false;
  }
}

export function buildLoginTraceLine(payload: LoginTracePayload): string {
  return JSON.stringify({
    ts: new Date().toISOString(),
    step: payload.step,
    host: payload.host,
    path: payload.path ?? '/',
    httpStatus: payload.httpStatus ?? null,
    status: payload.status,
    hasBduss: Boolean(payload.hasBduss),
    hasStoken: Boolean(payload.hasStoken),
    latencyMs: payload.latencyMs ?? 0,
  });
}

export function appendLoginTrace(payload: LoginTracePayload, isPackaged: boolean): void {
  if (isPackaged) return;
  const target = process.env[TRACE_LOGIN_ENV]?.trim();
  if (!target) return;
  try {
    fs.mkdirSync(path.dirname(target), { recursive: true });
    fs.appendFileSync(target, `${buildLoginTraceLine(payload)}\n`, 'utf8');
  } catch {
    // Tracing is best-effort and must never interfere with login.
  }
}

export function urlHostAndPath(rawUrl: string): { host: string; path: string } {
  try {
    const parsed = new URL(rawUrl);
    return {
      host: parsed.hostname.toLowerCase(),
      path: parsed.pathname || '/',
    };
  } catch {
    return { host: '', path: '/' };
  }
}

export function sanitizeSyncedAccount(account: Record<string, unknown>): Record<string, unknown> {
  const cleaned: Record<string, unknown> = {};
  for (const [k, v] of Object.entries(account)) {
    if (!SENSITIVE_CREDENTIAL_KEYS.has(k)) {
      cleaned[k] = v;
    }
  }
  return cleaned;
}

export function hashCredentialFingerprint(bduss: string, stoken?: string): string {
  return crypto
    .createHash('sha256')
    .update(`${bduss}\u0000${stoken ?? ''}`)
    .digest('hex')
    .slice(0, 24);
}

export function isSafeCookieValue(value: unknown): value is string {
  return typeof value === 'string' && value.length > 0 && !/[\x00-\x1f\x7f;]/.test(value);
}

export function hardenTabSession(
  partitionName: string,
  tabSession: Session,
  hardenedPartitions: Set<string>,
): void {
  if (typeof tabSession.setPermissionRequestHandler === 'function') {
    tabSession.setPermissionRequestHandler((_wc, _permission, callback) => {
      callback(false);
    });
  }
  if (typeof tabSession.setPermissionCheckHandler === 'function') {
    tabSession.setPermissionCheckHandler(() => false);
  }
  if (typeof tabSession.setDevicePermissionHandler === 'function') {
    tabSession.setDevicePermissionHandler(() => false);
  }
  if (typeof tabSession.setDisplayMediaRequestHandler === 'function') {
    tabSession.setDisplayMediaRequestHandler((_request, callback) => {
      callback({});
    });
  }
  if (typeof tabSession.setBluetoothPairingHandler === 'function') {
    tabSession.setBluetoothPairingHandler((_details, callback) => {
      callback({ confirmed: false });
    });
  }
  if (!hardenedPartitions.has(partitionName)) {
    hardenedPartitions.add(partitionName);
    if (typeof tabSession.on === 'function') {
      tabSession.on('will-download', (event, item) => {
        event.preventDefault();
        item.cancel();
      });
    }
  }
}

export function emptyAccountSpaces(): PersistedAccountSpaces {
  return {
    byAccountId: {},
    byUserId: {},
    byPortrait: {},
    labels: {},
  };
}

export function loadAccountSpaces(accountSpacesFile: string | null): PersistedAccountSpaces {
  if (!accountSpacesFile || !fs.existsSync(accountSpacesFile)) {
    return emptyAccountSpaces();
  }
  try {
    const parsed = JSON.parse(
      fs.readFileSync(accountSpacesFile, 'utf8'),
    ) as Partial<PersistedAccountSpaces>;
    return {
      byAccountId:
        parsed.byAccountId && typeof parsed.byAccountId === 'object'
          ? { ...parsed.byAccountId }
          : {},
      byUserId:
        parsed.byUserId && typeof parsed.byUserId === 'object'
          ? { ...parsed.byUserId }
          : {},
      byPortrait:
        parsed.byPortrait && typeof parsed.byPortrait === 'object'
          ? { ...parsed.byPortrait }
          : {},
      labels:
        parsed.labels && typeof parsed.labels === 'object'
          ? { ...parsed.labels }
          : {},
    };
  } catch {
    return emptyAccountSpaces();
  }
}

export function persistAccountSpaces(
  accountSpacesFile: string | null,
  accountSpaces: PersistedAccountSpaces,
): void {
  if (!accountSpacesFile) return;
  const tmpPath = `${accountSpacesFile}.tmp.${process.pid}.${crypto.randomBytes(6).toString('hex')}`;
  try {
    fs.mkdirSync(path.dirname(accountSpacesFile), { recursive: true, mode: 0o700 });
    fs.writeFileSync(tmpPath, JSON.stringify(accountSpaces, null, 2), {
      encoding: 'utf8',
      mode: 0o600,
    });
    fs.renameSync(tmpPath, accountSpacesFile);
  } catch (error) {
    try {
      if (fs.existsSync(tmpPath)) {
        fs.unlinkSync(tmpPath);
      }
    } catch {
      // Ignore temp file cleanup failures.
    }
    const msg = error instanceof Error ? error.message : String(error);
    console.warn(`[tabs] persist account spaces failed: ${msg}`);
  }
}

export function resolveAccountKeyAlias(
  accountSpaces: PersistedAccountSpaces,
  requested: string | undefined,
  isLoginTab: boolean,
): string {
  if (requested === undefined) {
    if (isLoginTab) {
      return normalizeAccountKey(
        `login_${Date.now()}_${crypto.randomBytes(3).toString('hex')}`,
      );
    }
    throw new Error(MISSING_ACCOUNT_KEY_ERROR);
  }
  const raw = requested.trim();
  if (!raw) {
    throw new Error('指定的账号空间不能为空');
  }
  if (!isLoginTab && raw.toLowerCase() === 'default') {
    throw new Error(MISSING_ACCOUNT_KEY_ERROR);
  }
  const mapped =
    accountSpaces.byAccountId[raw] ??
    accountSpaces.byUserId[raw] ??
    accountSpaces.byPortrait[raw];
  const resolved = normalizeAccountKey(mapped ?? raw);
  if (!isLoginTab && resolved.toLowerCase() === 'default') {
    throw new Error(MISSING_ACCOUNT_KEY_ERROR);
  }
  return resolved;
}

export function findAccountIdForKeyAlias(
  accountSpaces: PersistedAccountSpaces,
  resolvedKey: string,
  requestedKey?: string,
): string {
  for (const [accountId, mappedKey] of Object.entries(accountSpaces.byAccountId)) {
    if (
      (mappedKey === resolvedKey || normalizeAccountKey(mappedKey) === resolvedKey) &&
      accountId.trim()
    ) {
      return accountId.trim();
    }
  }
  const rawReq = requestedKey?.trim();
  if (rawReq) {
    // Refuse cross-account fallback if the requested key maps to a different partition.
    const resolvedReq = resolveAccountKeyAlias(accountSpaces, rawReq, true);
    if (resolvedReq !== resolvedKey) {
      return '';
    }
    return rawReq;
  }
  return resolvedKey;
}

export function linkAccountSpaceAlias(
  accountSpacesFile: string | null,
  accountSpaces: PersistedAccountSpaces,
  accountKey: string,
  syncedAccount: Record<string, unknown>,
  label?: string,
): void {
  if (typeof syncedAccount.id === 'string' && syncedAccount.id.trim()) {
    accountSpaces.byAccountId[syncedAccount.id.trim()] = accountKey;
  }
  if (typeof syncedAccount.user_id === 'string' && syncedAccount.user_id.trim()) {
    accountSpaces.byUserId[syncedAccount.user_id.trim()] = accountKey;
  } else if (typeof syncedAccount.user_id === 'number' && Number.isFinite(syncedAccount.user_id)) {
    accountSpaces.byUserId[String(syncedAccount.user_id)] = accountKey;
  }
  if (typeof syncedAccount.portrait === 'string' && syncedAccount.portrait.trim()) {
    accountSpaces.byPortrait[syncedAccount.portrait.trim()] = accountKey;
  }
  if (label?.trim()) {
    accountSpaces.labels[accountKey] = label.trim();
  }
  persistAccountSpaces(accountSpacesFile, accountSpaces);
}

export function clearAccountSpaceAliases(
  accountSpacesFile: string | null,
  accountSpaces: PersistedAccountSpaces,
  knownAccounts: Map<string, { accountKey: string; label: string }>,
  resolvedKey: string,
  raw: string,
): void {
  knownAccounts.delete(resolvedKey);
  delete accountSpaces.labels[resolvedKey];
  if (resolvedKey !== raw) {
    knownAccounts.delete(raw);
    delete accountSpaces.labels[raw];
  }
  for (const map of [
    accountSpaces.byAccountId,
    accountSpaces.byUserId,
    accountSpaces.byPortrait,
  ]) {
    for (const [alias, mappedKey] of Object.entries(map)) {
      if (mappedKey === resolvedKey || alias === raw) {
        delete map[alias];
      }
    }
  }
  persistAccountSpaces(accountSpacesFile, accountSpaces);
}

export function queueExternalUrlConfirmation(params: {
  pendingExternalUrls: Map<
    string,
    { url: string; host: string; expiresAt: number; accountKey: string }
  >;
  emitEvent: (event: DesktopEvent) => void;
  url: string;
  accountKey: string;
  tabId?: string;
}): void {
  const { pendingExternalUrls, emitEvent, url, accountKey, tabId } = params;
  const unwrapped = unwrapExternalUrl(url);
  if (!unwrapped) {
    console.warn('[tabs] dropped unsafe or invalid external URL');
    return;
  }
  const now = Date.now();
  for (const [key, entry] of pendingExternalUrls) {
    if (entry.expiresAt <= now) {
      pendingExternalUrls.delete(key);
    }
  }
  while (pendingExternalUrls.size >= MAX_PENDING_EXTERNAL_URLS) {
    const oldestKey = pendingExternalUrls.keys().next().value;
    if (oldestKey === undefined) break;
    pendingExternalUrls.delete(oldestKey);
  }
  const token = crypto.randomBytes(32).toString('hex');
  pendingExternalUrls.set(token, {
    url: unwrapped.targetUrl,
    host: unwrapped.host,
    expiresAt: now + EXTERNAL_URL_TOKEN_TTL_MS,
    accountKey,
  });
  emitEvent({
    type: 'external-url-request',
    token,
    url: unwrapped.targetUrl,
    host: unwrapped.host,
    tabId,
    accountKey,
  });
}
