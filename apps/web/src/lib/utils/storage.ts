/** 本机偏好读写。隐私模式、存储损坏或被禁用时静默降级为内存默认值。 */
function parsePrefValue<T>(
  raw: string,
  fallback: T,
  validate?: (value: unknown) => value is T,
): T {
  try {
    const parsed: unknown = JSON.parse(raw);
    if (parsed === null || parsed === undefined) return fallback;
    if (validate) {
      return validate(parsed) ? parsed : fallback;
    }
    if (typeof fallback === 'number') {
      return (typeof parsed === 'number' && Number.isFinite(parsed) ? parsed : fallback) as T;
    }
    if (typeof fallback === 'boolean') {
      return (typeof parsed === 'boolean' ? parsed : fallback) as T;
    }
    if (typeof fallback === 'string') {
      return (typeof parsed === 'string' ? parsed : fallback) as T;
    }
    if (Array.isArray(fallback)) {
      return (Array.isArray(parsed) ? parsed : fallback) as T;
    }
    if (fallback !== null && typeof fallback === 'object') {
      return (typeof parsed === 'object' && !Array.isArray(parsed) ? parsed : fallback) as T;
    }
    return parsed as T;
  } catch {
    return fallback;
  }
}

export function loadPref<T>(
  key: string,
  fallback: T,
  validate?: (value: unknown) => value is T,
): T {
  try {
    const raw = localStorage.getItem(`tp.${key}`);
    if (raw === null) return fallback;
    return parsePrefValue(raw, fallback, validate);
  } catch {
    return fallback;
  }
}

export function savePref(key: string, value: unknown): void {
  try {
    localStorage.setItem(`tp.${key}`, JSON.stringify(value));
  } catch {
    // 存不下就只在本次会话内生效
  }
}

const SCOPED_PREFIX = 'tp.acc.';

export function scopedStorageKey(scope: string, key: string): string {
  const safeScope = (scope || 'guest').trim() || 'guest';
  return `${SCOPED_PREFIX}${safeScope}.${key}`;
}

/**
 * 按账号作用域读写本机偏好。
 * 单账号升级时仅对首个非 guest 作用域执行一次旧键迁移读取，切换其他账号时严格隔离。
 */
export function loadScopedPref<T>(
  scope: string,
  key: string,
  fallback: T,
  legacyRawKeys: readonly string[] = [],
  validate?: (value: unknown) => value is T,
): T {
  const sKey = scopedStorageKey(scope, key);
  try {
    const raw = localStorage.getItem(sKey);
    if (raw !== null) return parsePrefValue(raw, fallback, validate);
    const migratedMarker = `${SCOPED_PREFIX}__migrated__.${key}`;
    if (scope && scope !== 'guest' && !localStorage.getItem(migratedMarker)) {
      for (const legacy of legacyRawKeys) {
        const legacyRaw = localStorage.getItem(legacy);
        if (legacyRaw !== null) {
          const val = parsePrefValue(legacyRaw, fallback, validate);
          try {
            localStorage.setItem(sKey, JSON.stringify(val));
            localStorage.setItem(migratedMarker, scope);
          } catch {
            // 忽略受限存储环境
          }
          return val;
        }
      }
    }
  } catch {
    return fallback;
  }
  return fallback;
}

export function saveScopedPref(scope: string, key: string, value: unknown): void {
  try {
    localStorage.setItem(scopedStorageKey(scope, key), JSON.stringify(value));
  } catch {
    // 存不下就只在本次会话内生效
  }
}
