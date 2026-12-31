import type {
  FootprintSource,
  JsonValue,
  UserCard,
  UserDossier,
  UserForumFootprint,
} from '$lib/types';
import { displayName, forumTitle, toDate, wholePercents } from '$lib/utils/format';
import { footprintSource, type Tone } from '$lib/utils/labels';

export const normalizeFname = (name: string) => name.trim().replace(/吧$/, '').toLowerCase();
export const pad2 = (n: number) => String(n).padStart(2, '0');
export const UTC8_OFFSET_MS = 8 * 3600_000;

/** 按 UTC+8 对齐后端日桶，避免跨时区浏览器与服务端热力图日期错位 */
export const localDayKey = (d: Date) => {
  const u = new Date(d.getTime() + UTC8_OFFSET_MS);
  return `${u.getUTCFullYear()}-${pad2(u.getUTCMonth() + 1)}-${pad2(u.getUTCDate())}`;
};

export const SERIES_COLORS = [
  'var(--accent)',
  '#4a8899',
  '#5f9473',
  '#b68a3c',
  '#7c6cb8',
  '#6d7d96',
] as const;

export const SNAPSHOT_SOURCE_LABELS: Record<string, { label: string; tone: Tone }> = {
  local_archive: { label: '本地留档', tone: 'neutral' },
  local_snapshot: { label: '本地留档', tone: 'neutral' },
  bawu_log: { label: '吧务日志', tone: 'danger' },
  search_fallback: { label: '历史检索', tone: 'neutral' },
  legacy_history_fallback: { label: '历史检索', tone: 'neutral' },
  history_inferred: { label: '历史检索', tone: 'neutral' },
};

export function mergeFootprints(
  existing: UserForumFootprint[],
  incoming: UserForumFootprint[],
): UserForumFootprint[] {
  const merged = existing.map((item) => ({ ...item, sources: [...item.sources] }));
  for (const next of incoming) {
    const key = normalizeFname(next.fname);
    const idx = merged.findIndex(
      (cur) =>
        (next.fid > 0 && cur.fid === next.fid) ||
        (key.length > 0 && normalizeFname(cur.fname) === key),
    );
    if (idx === -1) {
      merged.push({ ...next, sources: [...new Set(next.sources)] });
      continue;
    }
    const cur = merged[idx];
    const sources = [...new Set<FootprintSource>([...cur.sources, ...next.sources])];
    const lastActive =
      cur.last_active_at && next.last_active_at
        ? cur.last_active_at > next.last_active_at
          ? cur.last_active_at
          : next.last_active_at
        : (next.last_active_at ?? cur.last_active_at);
    merged[idx] = {
      ...cur,
      fid: next.fid > 0 ? next.fid : cur.fid,
      fname: cur.fname || next.fname,
      avatar_url: cur.avatar_url || next.avatar_url,
      is_follow: next.is_follow ?? cur.is_follow,
      level: Math.max(cur.level, next.level),
      level_name: next.level >= cur.level && next.level_name ? next.level_name : cur.level_name,
      post_count: Math.max(cur.post_count, next.post_count),
      sign_days: next.sign_days ?? cur.sign_days,
      bawu_role: next.bawu_role !== 'none' ? next.bawu_role : cur.bawu_role,
      sources,
      last_active_at: lastActive,
    };
  }
  return merged.sort((a, b) => {
    if (b.post_count !== a.post_count) return b.post_count - a.post_count;
    if (b.level !== a.level) return b.level - a.level;
    return (b.last_active_at ?? '').localeCompare(a.last_active_at ?? '');
  });
}

export function footprintMetric(fp: UserForumFootprint, hasPostCounts: boolean): number {
  return hasPostCounts ? fp.post_count : Math.max(fp.level, fp.is_follow ? 1 : 0);
}

export const sourceText = (sources: FootprintSource[]): string =>
  [...new Set(sources.map((s) => footprintSource[s]?.label).filter(Boolean))].join('、');

export interface ShareSegment {
  key: string;
  label: string;
  fname: string | null;
  value: number;
  pct: number;
  x: number;
  width: number;
  color: string;
}

export function buildShareBar(
  footprints: UserForumFootprint[],
  hasPostCounts: boolean,
): ShareSegment[] {
  const measured = footprints.filter((f) => footprintMetric(f, hasPostCounts) > 0);
  if (!measured.length) return [];
  const total = measured.reduce((sum, f) => sum + footprintMetric(f, hasPostCounts), 0);
  if (total <= 0) return [];
  const top = measured.slice(0, 5);
  const rest = measured.slice(5).reduce((sum, f) => sum + footprintMetric(f, hasPostCounts), 0);
  const raw: Array<{ key: string; label: string; fname: string | null; value: number; color: string }> =
    top.map((f, i) => ({
      key: `${f.fid}-${f.fname}`,
      label: forumTitle(f.fname),
      fname: f.fname,
      value: footprintMetric(f, hasPostCounts),
      color: SERIES_COLORS[i % SERIES_COLORS.length],
    }));
  if (rest > 0) {
    raw.push({
      key: '__other__',
      label: `其他 ${measured.length - top.length} 个吧`,
      fname: null,
      value: rest,
      color: 'var(--line-strong)',
    });
  }
  const pcts = wholePercents(raw.map((seg) => seg.value));
  let cursorX = 0;
  const widthTotal = 320;
  return raw.map((seg, idx) => {
    const width =
      idx === raw.length - 1
        ? Math.max(0, widthTotal - cursorX)
        : Math.max(0, (seg.value / total) * widthTotal);
    const out: ShareSegment = {
      ...seg,
      pct: pcts[idx],
      x: cursorX,
      width,
    };
    cursorX += width;
    return out;
  });
}

// 12 周日历热力图（12 列 × 7 行，末列对齐本周）
export interface CalendarCell {
  date: string;
  count: number;
  level: 0 | 1 | 2 | 3 | 4;
  col: number;
  row: number;
  isFuture: boolean;
}

export interface CalendarData {
  cells: CalendarCell[];
  monthTicks: Array<{ col: number; label: string }>;
  total: number;
  maxCount: number;
  peakDate: string;
  from: string;
  to: string;
}

export const startOfDay = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate());

/** 以某一天所在的周为最后一列，往前数 12 周的起点（周一） */
export function windowStart(end: Date): Date {
  const start = new Date(end);
  start.setDate(end.getDate() - (11 * 7 + ((end.getDay() + 6) % 7)));
  return start;
}

/**
 * 每天的发言数。时间轴里有具体时刻，按本地日期归到对应的格子；
 * 服务端只给了按天的合计时用它补足，取两者中较大的一份。
 */
export function computeDailyCounts(
  spokenAt: Date[],
  dailyActivity: UserDossier['daily_activity'] | undefined,
  recentStart: string,
): Map<string, number> {
  const own = new Map<string, number>();
  for (const at of spokenAt) own.set(localDayKey(at), (own.get(localDayKey(at)) ?? 0) + 1);
  const given = new Map<string, number>();
  for (const { date, count } of dailyActivity ?? []) {
    if (count > 0) given.set(date, (given.get(date) ?? 0) + count);
  }
  const sum = (m: Map<string, number>) =>
    [...m.entries()].reduce((n, [day, count]) => (day >= recentStart ? n + count : n), 0);
  if (sum(given) <= sum(own)) return own;
  for (const [day, count] of own) if (day < recentStart) given.set(day, count);
  return given;
}

export function computeCalendar(
  counts: Map<string, number>,
  today: Date,
): CalendarData {
  const start = windowStart(today);
  const cells: CalendarCell[] = [];
  const monthTicks: Array<{ col: number; label: string }> = [];
  let lastMonth = -1;
  let total = 0;
  let maxCount = 0;
  let peakDate = '';

  for (let col = 0; col < 12; col++) {
    for (let row = 0; row < 7; row++) {
      const d = new Date(start);
      d.setDate(start.getDate() + col * 7 + row);
      const key = localDayKey(d);
      const isFuture = d.getTime() > today.getTime();
      const count = isFuture ? 0 : (counts.get(key) ?? 0);
      total += count;
      if (count > maxCount) {
        maxCount = count;
        peakDate = key;
      }
      if (row === 0 && d.getMonth() !== lastMonth) {
        lastMonth = d.getMonth();
        monthTicks.push({ col, label: `${d.getMonth() + 1}月` });
      }
      cells.push({ date: key, count, level: 0, col, row, isFuture });
    }
  }

  for (const cell of cells) {
    if (cell.count <= 0 || maxCount <= 0) {
      cell.level = 0;
    } else {
      const ratio = cell.count / maxCount;
      cell.level = ratio <= 0.25 ? 1 : ratio <= 0.5 ? 2 : ratio <= 0.75 ? 3 : 4;
    }
  }

  return {
    cells,
    monthTicks,
    total,
    maxCount,
    peakDate,
    from: localDayKey(start),
    to: localDayKey(today),
  };
}

export function heatColor(level: 0 | 1 | 2 | 3 | 4): string {
  switch (level) {
    case 0:
      return 'var(--sunken)';
    case 1:
      return 'color-mix(in srgb, var(--accent) 26%, var(--sunken))';
    case 2:
      return 'color-mix(in srgb, var(--accent) 48%, var(--sunken))';
    case 3:
      return 'color-mix(in srgb, var(--accent) 74%, var(--sunken))';
    case 4:
      return 'var(--accent)';
  }
}

export interface HourlyData {
  bins: Array<{ hour: number; count: number }>;
  maxCount: number;
  total: number;
  peak: { hour: number; count: number } | null;
}

export function computeHourly(
  spokenAt: Date[],
  hourlyActivity: UserDossier['hourly_activity'] | undefined,
): HourlyData {
  const bins = Array.from({ length: 24 }, (_, hour) => ({ hour, count: 0 }));
  // 统一按北京时间（UTC+8）分桶，与服务端 dossier / history_analysis 口径一致
  const given = (hourlyActivity ?? []).filter((b) => b.hour >= 0 && b.hour <= 23);
  if (given.reduce((n, b) => n + b.count, 0) > spokenAt.length) {
    // 服务端 hourly_activity 已按北京时间（UTC+8）分桶
    for (const b of given) bins[b.hour].count += b.count;
  } else {
    for (const at of spokenAt) {
      const beijingHour = new Date(at.getTime() + 8 * 3600_000).getUTCHours();
      bins[beijingHour].count += 1;
    }
  }
  const maxCount = Math.max(0, ...bins.map((b) => b.count));
  const total = bins.reduce((sum, b) => sum + b.count, 0);
  const peak = maxCount > 0 ? (bins.find((b) => b.count === maxCount) ?? null) : null;
  return { bins, maxCount, total, peak };
}

export function formatCstParts(
  value: number | string | null | undefined,
): { iso: string; label: string } | null {
  const d = toDate(value);
  if (!d) return null;
  const shifted = new Date(d.getTime() + 480 * 60_000);
  const ymd = `${shifted.getUTCFullYear()}-${pad2(shifted.getUTCMonth() + 1)}-${pad2(shifted.getUTCDate())}`;
  const hm = `${pad2(shifted.getUTCHours())}:${pad2(shifted.getUTCMinutes())}`;
  return {
    iso: `${ymd}T${hm}:${pad2(shifted.getUTCSeconds())}+08:00`,
    label: `${ymd} ${hm} (UTC+8)`,
  };
}

export function buildDossierMaterial(params: {
  portrait: string;
  card: UserCard;
  dossier: UserDossier | null;
  postVisLabel: string;
  likeVisLabel: string;
  uniqueAliases: string[];
  footprints: UserForumFootprint[];
  calendar: CalendarData;
  hourly: HourlyData;
}): Record<string, JsonValue> {
  const {
    portrait,
    card,
    dossier,
    postVisLabel,
    likeVisLabel,
    uniqueAliases,
    footprints,
    calendar,
    hourly,
  } = params;
  const timeline = dossier?.timeline ?? [];
  const recentSamples = (timeline.length > 0 ? timeline : (card.recent_posts ?? []))
    .slice(0, 12)
    .map((item) => {
      const cst = formatCstParts(item.created_at);
      return {
        forum: item.fname ? forumTitle(item.fname) : '',
        title: (item.title || '').slice(0, 60),
        content: (item.content || '').replace(/\s+/g, ' ').trim().slice(0, 180),
        floor: item.floor ?? null,
        // 保持 ISO +08:00 可被 Date.parse 精确解析，避免裸 UTC 歧义
        created_at: cst ? cst.iso : item.created_at,
      };
    });
  return {
    portrait,
    nickname: displayName(card),
    tieba_uid: card.tieba_uid || null,
    ip_location: card.ip_location || null,
    tb_age: card.tb_age || null,
    post_num: card.post_num || 0,
    fan_num: card.fan_num || 0,
    visibility: dossier ? [postVisLabel, likeVisLabel] : [],
    aliases: dossier ? uniqueAliases.slice(0, 5) : [],
    forums: dossier
      ? footprints.slice(0, 10).map((f) => ({
          name: forumTitle(f.fname),
          level: f.level,
          posts: f.post_count,
        }))
      : [],
    activity: dossier
      ? {
          from: calendar.from,
          to: calendar.to,
          posts: calendar.total,
          peak_hour: hourly.peak?.hour ?? null,
        }
      : null,
    keywords: dossier ? dossier.top_keywords.slice(0, 10).map((k) => k.word) : [],
    recent_posts: recentSamples,
  };
}

export function buildAssistantDossierMaterial(
  raw: Record<string, JsonValue>,
): Record<string, JsonValue> {
  const cleaned: Record<string, JsonValue> = {};
  for (const [k, v] of Object.entries(raw)) {
    if (k === 'managed_forum_statuses' || k === 'forum_statuses' || k === 'bawu_role') continue;
    cleaned[k] = v;
  }
  if (Array.isArray(cleaned.recent_posts)) {
    cleaned.recent_posts = cleaned.recent_posts.map((post) => {
      if (!post || typeof post !== 'object' || Array.isArray(post)) return post;
      const entry = post as Record<string, JsonValue>;
      const rawTime = entry.created_at;
      const cst =
        typeof rawTime === 'number' || typeof rawTime === 'string'
          ? formatCstParts(rawTime)
          : null;
      return {
        ...entry,
        created_at: cst ? cst.label : String(rawTime ?? ''),
        created_at_cst: cst ? cst.label : String(rawTime ?? ''),
      };
    });
  }
  return {
    ...cleaned,
    profiling_intent: '单纯用户分析（客观画像），非吧务处置请求',
    target_user_bawu_note:
      '仅当资料明确标注目标用户为吧务时才可提及，绝不可将操作者管辖贴吧当成目标用户的吧务身份。',
    activity_note:
      '活跃小时分布按当前客户端本地时区聚合；解读作息请结合 ip_location 与带 UTC+8 标注的近期发言时间综合判断。',
  };
}
