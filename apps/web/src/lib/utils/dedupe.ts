/** 列表主键去重与兜底唯一 key：上游分页/合并偶发重复 ID 或 0 值时，界面永不抛 each_key_duplicate。 */

/** 主键去重：空值/0 视为无主键但保留（由下标兜底，不互相吞掉） */
export function dedupeBy<T>(
  items: readonly T[],
  keyOf: (item: T, index: number) => string | number | null | undefined,
): T[] {
  const seen = new Set<string>();
  const out: T[] = [];
  for (let i = 0; i < items.length; i += 1) {
    const item = items[i];
    const raw = keyOf(item, i);
    const key = raw === null || raw === undefined ? '' : String(raw).trim();
    if (key && key !== '0') {
      if (seen.has(key)) continue;
      seen.add(key);
    }
    out.push(item);
  }
  return out;
}

/** 兜底主键：有效主键原样返回（保留列表项身份与局部状态），否则退回下标 */
export function safePrimary(primary: string | number | null | undefined, idx: number): string {
  const key = primary === null || primary === undefined ? '' : String(primary).trim();
  return key && key !== '0' ? key : `__idx_${idx}`;
}

/** 复合唯一 key：即使上游偶发漏网重复 ID，也保证 each 块永不抛错 */
export function uniqueKey(primary: string | number | null | undefined, idx: number): string {
  const key = primary === null || primary === undefined ? '' : String(primary).trim();
  return key && key !== '0' ? `${key}#${idx}` : `__idx_${idx}`;
}
