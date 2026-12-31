/**
 * 操作确认卡的批量目标解析、勾选剔除状态计算与提交体构造工具。
 */

export interface ConfirmBatchTarget {
  /** 传给后端的目标标识 */
  target: string;
  /** 优先展示昵称，缺失时回退为目标标识 */
  displayName: string;
  /** 当昵称与目标标识不同时弱化展示目标标识 */
  secondaryTarget: string | null;
  /** 判定依据摘录（若有） */
  evidence: string | null;
}

export interface ConfirmActionBody {
  approve: boolean;
  approved: boolean;
  excluded_targets?: string[];
}

function pickString(value: unknown): string {
  if (typeof value === 'string') return value.trim();
  if (typeof value === 'number' && Number.isFinite(value)) return String(value);
  return '';
}

function isPlainRecord(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === 'object' && !Array.isArray(value);
}

/**
 * 从确认卡 payload.targets 解析可勾选复核的批量目标列表。
 * 兼容 `{ target, nick_name?, evidence? }` 对象与纯字符串两种形式，并按 target 去重保序。
 */
export function parseBatchTargets(payload: unknown): ConfirmBatchTarget[] {
  if (!isPlainRecord(payload) || !Array.isArray(payload.targets) || payload.targets.length === 0) {
    return [];
  }

  const result: ConfirmBatchTarget[] = [];
  const indexByTarget = new Map<string, number>();

  for (const raw of payload.targets) {
    let target = '';
    let nickName = '';
    let evidence = '';

    if (typeof raw === 'string') {
      target = raw.trim();
    } else if (isPlainRecord(raw)) {
      target =
        pickString(raw.target) ||
        pickString(raw.portrait) ||
        pickString(raw.user_name) ||
        pickString(raw.name) ||
        pickString(raw.tieba_uid) ||
        pickString(raw.uid);
      nickName =
        pickString(raw.nick_name) ||
        pickString(raw.display_name) ||
        pickString(raw.user_name) ||
        pickString(raw.name) ||
        pickString(raw.portrait);
      evidence = pickString(raw.evidence);
    }

    if (!target) continue;

    const displayName = nickName || target;
    const secondaryTarget = nickName && nickName !== target ? target : null;
    const normalizedEvidence = evidence || null;

    const existingIdx = indexByTarget.get(target);
    if (existingIdx !== undefined) {
      const prev = result[existingIdx];
      result[existingIdx] = {
        target: prev.target,
        displayName: prev.secondaryTarget ? prev.displayName : displayName,
        secondaryTarget: prev.secondaryTarget ?? secondaryTarget,
        evidence: prev.evidence ?? normalizedEvidence,
      };
      continue;
    }

    indexByTarget.set(target, result.length);
    result.push({
      target,
      displayName,
      secondaryTarget,
      evidence: normalizedEvidence,
    });
  }

  return result;
}

/** 切换单个目标的剔除状态（勾选 -> 取消勾选 / 取消勾选 -> 勾选） */
export function toggleExcludedTarget(excluded: readonly string[], target: string): string[] {
  if (excluded.includes(target)) {
    return excluded.filter((item) => item !== target);
  }
  return [...excluded, target];
}

/** 对当前名单执行反选，返回新的未勾选目标列表 */
export function invertExcludedTargets(
  items: readonly ConfirmBatchTarget[],
  excluded: readonly string[],
): string[] {
  const excludedSet = new Set(excluded);
  return items.filter((item) => !excludedSet.has(item.target)).map((item) => item.target);
}

/** 按当前名单顺序计算最终要传给后端的剔除目标列表 */
export function computeExcludedTargets(
  items: readonly ConfirmBatchTarget[],
  excluded: readonly string[],
): string[] {
  if (excluded.length === 0 || items.length === 0) return [];
  const excludedSet = new Set(excluded);
  return items.filter((item) => excludedSet.has(item.target)).map((item) => item.target);
}

/** 生成确认卡主按钮文案：有剔除目标时动态展示实际执行人数 */
export function formatConfirmButtonLabel(opts: {
  answering: boolean;
  totalTargets: number;
  selectedCount: number;
}): string {
  if (opts.answering) return '正在执行…';
  if (opts.totalTargets > 0 && opts.selectedCount < opts.totalTargets) {
    return `确认执行（${opts.selectedCount} 人）`;
  }
  return '确认执行';
}

/**
 * 构造确认接口请求体：仅在确认执行且存在有效剔除名单时附带 excluded_targets，
 * 取消或未剔除时不附带该字段，保持完全向下兼容。
 */
export function buildConfirmActionBody(
  approve: boolean,
  excludedTargets?: readonly string[],
): ConfirmActionBody {
  const body: ConfirmActionBody = {
    approve,
    approved: approve,
  };
  if (approve && excludedTargets && excludedTargets.length > 0) {
    const cleaned = [...new Set(excludedTargets.map((item) => item.trim()).filter(Boolean))];
    if (cleaned.length > 0) {
      body.excluded_targets = cleaned;
    }
  }
  return body;
}

export interface ConfirmDetailEntry {
  key: string;
  label?: string;
  value: string;
}

const FORUM_FIELD_KEYS = new Set(['fid', 'forum_name', 'fname']);

function normalizeForumDisplay(value: string): string {
  const trimmed = value.trim();
  if (!trimmed || trimmed === '（空）') return trimmed;
  if (/^\d+$/.test(trimmed)) return trimmed;
  return trimmed.endsWith('吧') ? trimmed : `${trimmed}吧`;
}

/**
 * 消除确认卡详情中重复的贴吧字段（例如同时包含 `fid` 与 `forum_name` / `fname`）。
 * 优先保留能解析出带「吧」字的完整名称，避免出现两行标签均为「贴吧」。
 */
export function dedupeConfirmForumEntries(entries: readonly ConfirmDetailEntry[]): ConfirmDetailEntry[] {
  const forumEntries = entries.filter((e) => FORUM_FIELD_KEYS.has(e.key));
  if (forumEntries.length <= 1) {
    return entries.map((e) =>
      e.key === 'forum_name' || e.key === 'fname'
        ? { ...e, value: normalizeForumDisplay(e.value) }
        : e,
    );
  }

  const normalized = forumEntries.map((e) => ({
    entry: e,
    display: normalizeForumDisplay(e.value),
  }));
  const preferred =
    normalized.find((item) => item.display.endsWith('吧') && item.entry.value.trim().endsWith('吧')) ??
    normalized.find((item) => item.display.endsWith('吧')) ??
    normalized[0];

  let emitted = false;
  const result: ConfirmDetailEntry[] = [];
  for (const e of entries) {
    if (!FORUM_FIELD_KEYS.has(e.key)) {
      result.push(e);
      continue;
    }
    if (!emitted) {
      emitted = true;
      result.push({ ...preferred.entry, value: preferred.display });
    }
  }
  return result;
}
