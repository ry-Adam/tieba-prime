import type { WebContentsView } from 'electron';
import type {
  AccountRole,
  DesktopEvent,
  WebTabInfo,
} from '../../shared/types';
import type { CoreProcessManager } from '../core-process';
import type { ViewportCoordinator } from '../viewport-coordinator';

export interface TabRecord {
  info: WebTabInfo;
  view: WebContentsView;
  cleanupFns: Array<() => void>;
}

export interface LoginWatcherState {
  syncInFlight: boolean;
  lastSyncedHash: string | null;
  stokenExchangeTriggered: boolean;
  debounceTimer: NodeJS.Timeout | null;
}

export interface LoginTracePayload {
  step: string;
  host: string;
  path?: string;
  httpStatus?: number | null;
  status: string;
  hasBduss: boolean;
  hasStoken: boolean;
  latencyMs?: number;
}

export type FetchDesktopAccountCookiesFn = (
  accountId: string,
  timeoutMs?: number,
) => Promise<{ skipped: boolean; bduss?: string; stoken?: string } | null>;

export interface ElectronViewBinder {
  bind(id: string, view: WebContentsView): void;
  unbind(id: string): void;
}

export interface BrowserTabManagerOptions {
  mainWindow: Electron.BrowserWindow;
  coordinator: ViewportCoordinator;
  viewBinder: ElectronViewBinder;
  coreProcess: CoreProcessManager;
  fetchAccountCookies?: FetchDesktopAccountCookiesFn;
  userDataDir?: string;
  isPackaged?: boolean;
  maxTabs?: number;
  emitEvent: (event: DesktopEvent) => void;
  openExternalUrl?: (url: string) => Promise<void> | void;
}

export interface PersistedAccountSpaces {
  byAccountId: Record<string, string>;
  byUserId: Record<string, string>;
  byPortrait: Record<string, string>;
  labels: Record<string, string>;
}

export const TIEBA_INDEX_URL = 'https://tieba.baidu.com/index.html';
export const TRACE_LOGIN_ENV = 'TIEBA_PRIME_TRACE_LOGIN_PATH';
export const MISSING_ACCOUNT_KEY_ERROR = '打开内嵌贴吧页面必须指定具体账号';
export const EXTERNAL_URL_TOKEN_TTL_MS = 60_000;
export const MAX_PENDING_EXTERNAL_URLS = 32;
export const COOKIE_PREINJECT_TIMEOUT_MS = 1_500;
export const MAX_CONCURRENT_TABS = 12;
export const DEFAULT_ROLE: AccountRole = 'reader';

export const SENSITIVE_CREDENTIAL_KEYS: ReadonlySet<string> = new Set([
  'bduss',
  'stoken',
  'BDUSS',
  'STOKEN',
  'ptoken',
  'PTOKEN',
]);

export const ALLOWED_SUBFRAME_HOSTS: ReadonlySet<string> = new Set([
  'passport.bdimg.com',
  'wkstatic.bdimg.com',
  'ppui-static-wap.cdn.bcebos.com',
  'tb1.bdstatic.com',
  'tb2.bdstatic.com',
  'gss0.bdstatic.com',
  'imgsa.baidu.com',
  'c.tieba.baidu.com',
  'tiebac.baidu.com',
  'm.baidu.com',
]);
