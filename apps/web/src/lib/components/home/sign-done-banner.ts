export const SIGN_DONE_HIDE_MS = 8_000;
export const SIGN_DONE_STORAGE_PREFIX = 'tp.signDoneSeen.';

const DATE_KEY_RE = /^\d{4}-\d{2}-\d{2}$/;

const BEIJING_DATE_FORMATTER = new Intl.DateTimeFormat('en-CA', {
  timeZone: 'Asia/Shanghai',
  year: 'numeric',
  month: '2-digit',
  day: '2-digit',
});

export interface StorageLike {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
}

export interface SignDoneBannerState {
  total: number;
  signed: number;
  failed: number;
  signing: boolean;
  signCountKnown?: boolean;
}

export interface SignDoneSeenRecord {
  date: string;
}

export interface SignDoneVisibilityInput {
  state: SignDoneBannerState;
  seenToday: boolean;
  activeInSession: boolean;
  dismissedInSession: boolean;
  hasBaseProgressBar: boolean;
}

export function getBeijingDateKey(now: Date | number = Date.now()): string {
  const parts = BEIJING_DATE_FORMATTER.formatToParts(now);
  const year = parts.find((p) => p.type === 'year')?.value ?? '';
  const month = parts.find((p) => p.type === 'month')?.value ?? '';
  const day = parts.find((p) => p.type === 'day')?.value ?? '';
  return `${year}-${month}-${day}`;
}

export function signDoneStorageKey(accountKey: string): string {
  const safeKey = accountKey.trim() || 'guest';
  return `${SIGN_DONE_STORAGE_PREFIX}${safeKey}`;
}

function resolveStorage(storage?: StorageLike | null): StorageLike | null {
  if (storage !== undefined) return storage;
  try {
    return typeof localStorage !== 'undefined' ? localStorage : null;
  } catch {
    return null;
  }
}

export function isSignCompletedToday(state: SignDoneBannerState): boolean {
  const known = state.signCountKnown ?? true;
  return (
    known &&
    state.total > 0 &&
    state.signed >= state.total &&
    !state.signing &&
    state.failed === 0
  );
}

export function readSignDoneSeenDate(
  accountKey: string,
  storage?: StorageLike | null,
): string | null {
  const target = resolveStorage(storage);
  if (!target) return null;
  try {
    const raw = target.getItem(signDoneStorageKey(accountKey));
    if (!raw) return null;
    const parsed: unknown = JSON.parse(raw);
    if (
      parsed !== null &&
      typeof parsed === 'object' &&
      'date' in parsed &&
      typeof (parsed as SignDoneSeenRecord).date === 'string' &&
      DATE_KEY_RE.test((parsed as SignDoneSeenRecord).date)
    ) {
      return (parsed as SignDoneSeenRecord).date;
    }
    return null;
  } catch {
    return null;
  }
}

export function hasSeenSignDoneToday(
  accountKey: string,
  dateKey: string,
  storage?: StorageLike | null,
): boolean {
  return readSignDoneSeenDate(accountKey, storage) === dateKey;
}

export function markSignDoneSeen(
  accountKey: string,
  dateKey: string,
  storage?: StorageLike | null,
): boolean {
  const target = resolveStorage(storage);
  if (!target) return false;
  try {
    const record: SignDoneSeenRecord = { date: dateKey };
    target.setItem(signDoneStorageKey(accountKey), JSON.stringify(record));
    return true;
  } catch {
    return false;
  }
}

export function shouldShowSignProgressBar(input: SignDoneVisibilityInput): boolean {
  if (!isSignCompletedToday(input.state)) {
    return input.hasBaseProgressBar;
  }
  if (input.dismissedInSession) return false;
  return input.activeInSession || !input.seenToday;
}

export interface SignDoneControllerOptions {
  storage?: StorageLike | null;
  hideMs?: number;
  now?: () => number;
  setTimer?: (fn: () => void, ms: number) => ReturnType<typeof setTimeout>;
  clearTimer?: (handle: ReturnType<typeof setTimeout>) => void;
  onVisibilityChange?: () => void;
}

export interface SignDoneControllerSyncInput {
  accountKey: string;
  state: SignDoneBannerState;
  paneVisible: boolean;
}

/**
 * 纯状态机：管理「今日已全部签到」进度条的一次性展示、<=10s 自动隐藏与切页/跨日/切号隔离。
 * - 未完成 / 签到中 / 有失败：始终由外层进度条逻辑展示，且不提前写入 seen。
 * - 完成态首次在可见页面展示：立即展示并持久化 today seen，同时启动 8s 自动隐藏计时器。
 * - 若 8s 内切走再切回、或 8s 到期、或刷新重进：同一北京时间日期与账号不再展示。
 * - 若用户在当前页从 signing -> 完成态：即使此前曾标记过 seen，也在本次完成时展示一次（8s）。
 */
export function createSignDoneBannerController(options: SignDoneControllerOptions = {}) {
  const hideMs = Math.min(10_000, Math.max(0, options.hideMs ?? SIGN_DONE_HIDE_MS));
  const now = options.now ?? (() => Date.now());
  const setTimer = options.setTimer ?? ((fn, ms) => setTimeout(fn, ms));
  const clearTimer = options.clearTimer ?? ((handle) => clearTimeout(handle));

  let activeKey: string | null = null;
  let dismissedKey: string | null = null;
  let timer: ReturnType<typeof setTimeout> | null = null;
  let wasSigning = false;
  let prevAccountKey = '';
  let prevDateKey = '';
  let prevPaneVisible = false;

  const stopTimer = () => {
    if (timer !== null) {
      clearTimer(timer);
      timer = null;
    }
  };

  const sessionKeyFor = (accountKey: string, dateKey: string): string =>
    accountKey ? `${accountKey}:${dateKey}` : '';

  const startAutoHide = (accountKey: string, dateKey: string, key: string) => {
    stopTimer();
    markSignDoneSeen(accountKey, dateKey, options.storage);
    timer = setTimer(() => {
      timer = null;
      if (activeKey === key) {
        activeKey = null;
      }
      dismissedKey = key;
      markSignDoneSeen(accountKey, dateKey, options.storage);
      options.onVisibilityChange?.();
    }, hideMs);
  };

  return {
    get hideMs() {
      return hideMs;
    },
    isActiveFor(accountKey: string, dateKey: string): boolean {
      const key = sessionKeyFor(accountKey, dateKey);
      return key !== '' && activeKey === key && dismissedKey !== key;
    },
    isDismissedFor(accountKey: string, dateKey: string): boolean {
      const key = sessionKeyFor(accountKey, dateKey);
      return key !== '' && dismissedKey === key;
    },
    shouldShow(
      accountKey: string,
      dateKey: string,
      state: SignDoneBannerState,
      hasBaseProgressBar: boolean,
    ): boolean {
      const key = sessionKeyFor(accountKey, dateKey);
      const seenToday = key !== '' && hasSeenSignDoneToday(accountKey, dateKey, options.storage);
      return shouldShowSignProgressBar({
        state,
        seenToday,
        activeInSession: key !== '' && activeKey === key,
        dismissedInSession: key !== '' && dismissedKey === key,
        hasBaseProgressBar,
      });
    },
    sync(input: SignDoneControllerSyncInput): { dateKey: string; active: boolean; dismissed: boolean } {
      const dateKey = getBeijingDateKey(now());
      const accountKey = input.accountKey.trim();
      const key = sessionKeyFor(accountKey, dateKey);
      const completed = isSignCompletedToday(input.state);
      const sameContext = accountKey === prevAccountKey && dateKey === prevDateKey;
      const justFinishedSigning = sameContext && wasSigning && !input.state.signing;
      wasSigning = input.state.signing;

      if (!sameContext) {
        stopTimer();
        activeKey = null;
        dismissedKey = null;
        prevAccountKey = accountKey;
        prevDateKey = dateKey;
      }

      if (!key || !completed) {
        if (activeKey !== null) {
          stopTimer();
          activeKey = null;
        }
        if (!input.state.signing && !completed) {
          dismissedKey = null;
        }
        prevPaneVisible = input.paneVisible;
        return { dateKey, active: false, dismissed: false };
      }

      // 从可见切为不可见：若已展示过，立即收起并停止计时，切回来不再显示
      if (!input.paneVisible) {
        if (prevPaneVisible && activeKey === key) {
          stopTimer();
          activeKey = null;
          dismissedKey = key;
          markSignDoneSeen(accountKey, dateKey, options.storage);
        }
        prevPaneVisible = false;
        return { dateKey, active: false, dismissed: dismissedKey === key };
      }

      prevPaneVisible = true;

      if (justFinishedSigning) {
        activeKey = key;
        dismissedKey = null;
        startAutoHide(accountKey, dateKey, key);
        return { dateKey, active: true, dismissed: false };
      }

      if (activeKey === key && dismissedKey !== key) {
        return { dateKey, active: true, dismissed: false };
      }

      if (dismissedKey === key) {
        return { dateKey, active: false, dismissed: true };
      }

      if (!hasSeenSignDoneToday(accountKey, dateKey, options.storage)) {
        activeKey = key;
        dismissedKey = null;
        startAutoHide(accountKey, dateKey, key);
        return { dateKey, active: true, dismissed: false };
      }

      return { dateKey, active: false, dismissed: false };
    },
    dispose(): void {
      stopTimer();
      if (activeKey !== null && prevAccountKey && prevDateKey) {
        markSignDoneSeen(prevAccountKey, prevDateKey, options.storage);
        dismissedKey = activeKey;
      }
      activeKey = null;
    },
  };
}
