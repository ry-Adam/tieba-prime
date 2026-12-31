import type { Session } from 'electron';
import { isBaiduCookieDomain } from '../../shared/tieba-url';
import { redactDiagnosticText } from '../diagnostic-bundle';
import type { AccountRole, DesktopEvent } from '../../shared/types';
import type { CoreProcessManager } from '../core-process';
import {
  appendLoginTrace,
  hashCredentialFingerprint,
  isSafeCookieValue,
  isTiebaHostUrl,
  sanitizeSyncedAccount,
  urlHostAndPath,
} from './session-utils';
import {
  COOKIE_PREINJECT_TIMEOUT_MS,
  TIEBA_INDEX_URL,
  type FetchDesktopAccountCookiesFn,
  type LoginWatcherState,
  type TabRecord,
} from './types';

export function resolveBaiduAuthCookies(
  tiebaCookies: ReadonlyArray<{ name: string; value?: string }>,
  domainCookies: ReadonlyArray<{ name: string; value?: string }>,
): { bduss?: string; stoken?: string; hasTiebaStoken: boolean } {
  const findVal = (
    list: ReadonlyArray<{ name: string; value?: string }>,
    name: string,
  ): string | undefined => {
    const val = list.find((c) => c.name === name && c.value?.trim())?.value?.trim();
    return val || undefined;
  };

  const bduss =
    findVal(tiebaCookies, 'BDUSS') ??
    findVal(domainCookies, 'BDUSS') ??
    findVal(tiebaCookies, 'BDUSS_BFESS') ??
    findVal(domainCookies, 'BDUSS_BFESS');
  const tiebaStoken = findVal(tiebaCookies, 'STOKEN');
  const stoken = tiebaStoken ?? findVal(domainCookies, 'STOKEN');

  return {
    bduss,
    stoken,
    hasTiebaStoken: Boolean(tiebaStoken),
  };
}

export async function preInjectTabCookies(params: {
  tabSession: Session;
  partitionName: string;
  accountId: string;
  fetchAccountCookies?: FetchDesktopAccountCookiesFn;
  injectingPartitions: Map<string, number>;
}): Promise<void> {
  const { tabSession, partitionName, accountId, fetchAccountCookies, injectingPartitions } = params;
  if (!fetchAccountCookies || !accountId.trim()) return;

  let timer: NodeJS.Timeout | undefined;
  let result: { skipped: boolean; bduss?: string; stoken?: string } | null = null;
  try {
    result = await Promise.race([
      fetchAccountCookies(accountId, COOKIE_PREINJECT_TIMEOUT_MS),
      new Promise<null>((resolve) => {
        timer = setTimeout(() => resolve(null), COOKIE_PREINJECT_TIMEOUT_MS);
      }),
    ]);
  } catch {
    return;
  } finally {
    if (timer) clearTimeout(timer);
  }

  if (!result || result.skipped) return;
  const bduss = typeof result.bduss === 'string' ? result.bduss.trim() : '';
  const stoken = typeof result.stoken === 'string' ? result.stoken.trim() : '';
  if (!isSafeCookieValue(bduss)) return;
  const safeStoken = isSafeCookieValue(stoken) ? stoken : undefined;

  if (!tabSession.cookies || typeof tabSession.cookies.set !== 'function') {
    return;
  }

  try {
    const existingCookies =
      typeof tabSession.cookies.get === 'function'
        ? await tabSession.cookies.get({ domain: 'baidu.com' }).catch(() => [])
        : [];
    const existingBduss = existingCookies
      .find((c) => c.name === 'BDUSS' && c.value?.trim())
      ?.value?.trim();
    const existingStoken = existingCookies
      .find((c) => c.name === 'STOKEN' && c.value?.trim())
      ?.value?.trim();
    if (
      existingBduss &&
      hashCredentialFingerprint(existingBduss, existingStoken) ===
        hashCredentialFingerprint(bduss, safeStoken)
    ) {
      return;
    }

    injectingPartitions.set(
      partitionName,
      (injectingPartitions.get(partitionName) ?? 0) + 1,
    );
    try {
      await tabSession.cookies.set({
        url: 'https://tieba.baidu.com',
        name: 'BDUSS',
        value: bduss,
        domain: '.baidu.com',
        path: '/',
        secure: true,
        httpOnly: true,
        sameSite: 'lax',
      });
      if (safeStoken) {
        await tabSession.cookies.set({
          url: 'https://tieba.baidu.com',
          name: 'STOKEN',
          value: safeStoken,
          domain: '.baidu.com',
          path: '/',
          secure: true,
          httpOnly: true,
          sameSite: 'lax',
        });
      }
    } finally {
      const nextCount = (injectingPartitions.get(partitionName) ?? 1) - 1;
      if (nextCount <= 0) {
        injectingPartitions.delete(partitionName);
      } else {
        injectingPartitions.set(partitionName, nextCount);
      }
    }
  } catch {
    // Never log cookie values or raw errors containing sensitive payloads.
    console.warn('[tabs] cookie pre-injection failed; continuing to load tab');
  }
}

export function attachLoginCookieWatcher(params: {
  tabId: string;
  partitionName: string;
  tabSession: Session;
  cleanupFns: Array<() => void>;
  loginStates: Map<string, LoginWatcherState>;
  injectingPartitions: Map<string, number>;
  onScheduleCheck: (tabId: string, tabSession: Session) => void;
}): void {
  const {
    tabId,
    partitionName,
    tabSession,
    cleanupFns,
    loginStates,
    injectingPartitions,
    onScheduleCheck,
  } = params;

  loginStates.set(tabId, {
    syncInFlight: false,
    lastSyncedHash: null,
    stokenExchangeTriggered: false,
    debounceTimer: null,
  });

  const onCookieChanged = (
    _event: Electron.Event,
    cookie: Electron.Cookie,
    _cause: string,
    removed: boolean,
  ) => {
    if (removed) return;
    if ((injectingPartitions.get(partitionName) ?? 0) > 0) return;
    const domain = cookie.domain?.toLowerCase() ?? '';
    if (!isBaiduCookieDomain(domain)) return;
    if (
      cookie.name === 'BDUSS' ||
      cookie.name === 'BDUSS_BFESS' ||
      cookie.name === 'STOKEN'
    ) {
      onScheduleCheck(tabId, tabSession);
    }
  };

  tabSession.cookies.on('changed', onCookieChanged);
  cleanupFns.push(() => {
    tabSession.cookies.removeListener('changed', onCookieChanged);
  });
}

export async function trySyncLoginAccount(params: {
  tabId: string;
  tabSession: Session;
  tabs: Map<string, TabRecord>;
  loginStates: Map<string, LoginWatcherState>;
  coreProcess: CoreProcessManager;
  isPackaged: boolean | undefined;
  emitEvent: (event: DesktopEvent) => void;
  registerKnownAccount: (accountKey: string, label?: string) => void;
  linkAccountSpace: (
    accountKey: string,
    syncedAccount: Record<string, unknown>,
    label?: string,
  ) => void;
}): Promise<void> {
  const {
    tabId,
    tabSession,
    tabs,
    loginStates,
    coreProcess,
    isPackaged,
    emitEvent,
    registerKnownAccount,
    linkAccountSpace,
  } = params;

  const record = tabs.get(tabId);
  const state = loginStates.get(tabId);
  const packaged = isPackaged !== false;
  if (!record || !state || state.syncInFlight) return;

  state.syncInFlight = true;
  try {
    const [tiebaCookies, domainCookies] = await Promise.all([
      tabSession.cookies.get({ url: 'https://tieba.baidu.com/' }),
      tabSession.cookies.get({ domain: 'baidu.com' }),
    ]);
    const { bduss, stoken } = resolveBaiduAuthCookies(tiebaCookies, domainCookies);
    const { host, path: pagePath } = urlHostAndPath(record.info.url);

    if (!bduss || bduss.length < 20) {
      appendLoginTrace(
        {
          step: 'cookie_check',
          host,
          path: pagePath,
          status: 'waiting_bduss',
          hasBduss: false,
          hasStoken: Boolean(stoken),
        },
        packaged,
      );
      return;
    }

    // Two-stage exchange: if BDUSS arrived on passport before Tieba issued STOKEN,
    // nudge the login tab once to tieba.baidu.com/index.html to mint STOKEN.
    if (
      record.info.isLoginTab &&
      !stoken &&
      !state.stokenExchangeTriggered &&
      !isTiebaHostUrl(record.info.url)
    ) {
      state.stokenExchangeTriggered = true;
      appendLoginTrace(
        {
          step: 'stoken_exchange',
          host,
          path: '/index.html',
          status: 'redirect',
          hasBduss: true,
          hasStoken: false,
        },
        packaged,
      );
      if (!record.view.webContents.isDestroyed()) {
        void record.view.webContents.loadURL(TIEBA_INDEX_URL).catch((error) => {
          const msg = redactDiagnosticText(
            error instanceof Error ? error.message : String(error),
          );
          console.warn(`[tabs] stoken exchange loadURL failed for ${tabId}: ${msg}`);
        });
      }
      return;
    }

    const fingerprint = hashCredentialFingerprint(bduss, stoken);
    if (state.lastSyncedHash === fingerprint) {
      return;
    }

    const role: AccountRole = record.info.role ?? 'moderator';
    const syncStart = Date.now();
    const response = await coreProcess.fetchCoreApi<Record<string, unknown>>(
      '/api/accounts/from-browser',
      {
        method: 'POST',
        body: JSON.stringify({
          label: record.info.label,
          role,
          bduss,
          stoken: stoken || undefined,
        }),
      },
    );

    appendLoginTrace(
      {
        step: 'account_sync',
        host,
        path: '/api/accounts/from-browser',
        httpStatus: response.ok ? 200 : null,
        status: response.ok ? 'ok' : 'error',
        hasBduss: true,
        hasStoken: Boolean(stoken),
        latencyMs: Date.now() - syncStart,
      },
      packaged,
    );

    if (!response.ok) {
      emitEvent({
        type: 'account-sync-error',
        message: response.error || '账号登录态同步失败',
        tabId,
      });
      return;
    }

    state.lastSyncedHash = fingerprint;
    const syncedAccount = sanitizeSyncedAccount(response.data ?? {});
    const displayName =
      (typeof syncedAccount.nick_name === 'string' && syncedAccount.nick_name) ||
      (typeof syncedAccount.user_name === 'string' && syncedAccount.user_name) ||
      (typeof syncedAccount.label === 'string' && syncedAccount.label) ||
      record.info.label;
    if (displayName) {
      registerKnownAccount(record.info.accountKey, displayName);
    }
    linkAccountSpace(record.info.accountKey, syncedAccount, displayName);

    // Never forward BDUSS/STOKEN back over IPC.
    emitEvent({
      type: 'account-synced',
      account: syncedAccount,
      role,
      tabId,
    });
  } catch (error) {
    const message = redactDiagnosticText(
      error instanceof Error ? error.message : String(error),
    );
    emitEvent({
      type: 'account-sync-error',
      message: `读取登录状态失败：${message}`,
      tabId,
    });
  } finally {
    state.syncInFlight = false;
  }
}
