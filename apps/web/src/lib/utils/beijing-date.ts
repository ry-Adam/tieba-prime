const BEIJING_OFFSET_MS = 8 * 60 * 60 * 1000;

/**
 * 贴吧签到以北京时间（UTC+8）自然日 00:00 跨日重置。
 * 与客户端本地时区无关，确保海外时区设备与服务端 `today_cst_date()` 完全一致。
 */
export function getBeijingDateKey(now: Date | number = Date.now()): string {
  const ms = typeof now === 'number' ? now : now.getTime();
  const cst = new Date(ms + BEIJING_OFFSET_MS);
  const y = cst.getUTCFullYear();
  const m = String(cst.getUTCMonth() + 1).padStart(2, '0');
  const d = String(cst.getUTCDate()).padStart(2, '0');
  return `${y}-${m}-${d}`;
}

/**
 * 判断签到关注吧快照是否来自更早的北京自然日；若已跨日，仅保留贴吧名称/头像/等级等
 * 基础元信息用于瞬开渲染，将所有昨日签到态（`is_sign_in`、`svip_is_sign`、`today_exp`）归零。
 */
export function sanitizeSignForumsForDate<
  F extends { is_sign_in: boolean },
  T extends {
    svip_is_sign: boolean;
    today_exp: number | bigint;
    forums: F[];
  },
>(snapshot: T, cachedAtMs: number, nowMs: number = Date.now()): { snapshot: T; crossedDay: boolean } {
  if (getBeijingDateKey(cachedAtMs) === getBeijingDateKey(nowMs)) {
    return { snapshot, crossedDay: false };
  }
  const forums = snapshot.forums.map((f) => (f.is_sign_in ? { ...f, is_sign_in: false } : f));
  const zeroExp = (typeof snapshot.today_exp === 'bigint' ? BigInt(0) : 0) as T['today_exp'];
  return {
    snapshot: {
      ...snapshot,
      svip_is_sign: false,
      today_exp: zeroExp,
      forums,
    },
    crossedDay: true,
  };
}
