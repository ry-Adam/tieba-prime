/** 贴吧接口的时间是秒级时间戳，本地记录是 ISO 字符串，统一转成 Date。 */
export function toDate(value: number | string | null | undefined): Date | null {
  if (value === null || value === undefined || value === 0 || value === '') return null;
  const date = typeof value === 'number' ? new Date(value < 1e12 ? value * 1000 : value) : new Date(value);
  return Number.isNaN(date.getTime()) ? null : date;
}

const pad = (n: number) => String(n).padStart(2, '0');
const clock = (d: Date) => `${pad(d.getHours())}:${pad(d.getMinutes())}`;

export function timeAgo(value: number | string | null | undefined, now = Date.now()): string {
  const date = toDate(value);
  if (!date) return '';
  const diffMs = now - date.getTime();
  if (diffMs < 60_000) return '刚刚';
  const minutes = Math.floor(diffMs / 60_000);
  if (minutes < 60) return `${minutes} 分钟前`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours} 小时前`;
  const days = Math.floor(hours / 24);
  if (days < 30) return `${days} 天前`;
  const today = new Date(now);
  const mmdd = `${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
  return date.getFullYear() === today.getFullYear() ? mmdd : `${date.getFullYear()}-${mmdd}`;
}

export function fullTime(value: number | string | null | undefined): string {
  const d = toDate(value);
  return d ? `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${clock(d)}` : '';
}

const beijingTimeFormatter = new Intl.DateTimeFormat('en-CA', {
  timeZone: 'Asia/Shanghai',
  year: 'numeric',
  month: '2-digit',
  day: '2-digit',
  hour: '2-digit',
  minute: '2-digit',
  hour12: false,
});

/** 固定北京时间（UTC+8），用于吧务操作日志等需要与贴吧服务端时间对齐的场景。 */
export function fullTimeBeijing(value: number | string | null | undefined): string {
  const d = toDate(value);
  if (!d) return '';
  const parts = beijingTimeFormatter.formatToParts(d);
  const pick = (type: Intl.DateTimeFormatPartTypes) =>
    parts.find((p) => p.type === type)?.value ?? '';
  const hour = pick('hour') === '24' ? '00' : pick('hour');
  return `${pick('year')}-${pick('month')}-${pick('day')} ${hour}:${pick('minute')}`;
}

/** 倒计时：「还有 2 天 3 小时」 */
export function countdown(value: string | null | undefined, now = Date.now()): string {
  const date = toDate(value);
  if (!date) return '未安排';
  const minutes = Math.ceil((date.getTime() - now) / 60_000);
  if (minutes <= 0) return '即将执行';
  if (minutes < 60) return `${minutes} 分钟后`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours} 小时 ${minutes % 60} 分后`;
  return `${Math.floor(hours / 24)} 天 ${hours % 24} 小时后`;
}

export function countText(value: number | null | undefined): string {
  const n = value ?? 0;
  if (n < 10_000) return String(n);
  if (n < 1e8) return `${trimZero(n / 1e4)}万`;
  return `${trimZero(n / 1e8)}亿`;
}
const trimZero = (n: number) => n.toFixed(n < 100 ? 1 : 0).replace(/\.0$/, '');

export const percent = (value: number) => `${Math.round(value * 100)}%`;

export interface NameableUser {
  nick_name?: string | null;
  name_show?: string | null;
  user_name?: string | null;
  portrait?: string | null;
  tieba_uid?: number | bigint | string | null;
  user_id?: number | bigint | string | null;
}

/**
 * 视觉空白字符集合：普通空白、软连字符、组合字形连接符、蒙古语元音分隔符、
 * 零宽与双向控制符、盲文/韩文填充空白、Unicode 变体选择符及控制符。
 */
const INVISIBLE_NAME_RE =
  // oxlint-disable-next-line no-misleading-character-class
  /[\s\u00AD\u034F\u180E\u200B-\u200F\u202A-\u202E\u2060-\u206F\u2800\u3164\uFE00-\uFE0F\uFEFF\uFFA0\p{Cc}\u{E0100}-\u{E01EF}]+/gu;

/** 剥离空白、零宽、变体选择符、盲文/韩文填充及控制符后长度为 0 即判定视觉空白 */
export function isVisuallyBlankName(raw?: string | null): boolean {
  if (raw == null) return true;
  return raw.replace(INVISIBLE_NAME_RE, '').length === 0;
}

/** 清洗用户名：过滤空串、视觉空白及无意义占位 "-" / "—" */
export function cleanRealUserName(raw?: string | null): string {
  if (!raw) return '';
  const trimmed = raw.trim();
  if (!trimmed || trimmed === '-' || trimmed === '—' || isVisuallyBlankName(trimmed)) return '';
  return trimmed;
}

/** 将隐形昵称转换为可读 Unicode 码点摘要（最多展示前 6 个） */
export function formatInvisibleCodepoints(raw: string, maxCount = 6): string {
  if (!raw) return '';
  const chars = Array.from(raw);
  const limit = Math.max(1, maxCount);
  const summary = chars
    .slice(0, limit)
    .map((ch) => `U+${(ch.codePointAt(0) ?? 0).toString(16).toUpperCase().padStart(4, '0')}`)
    .join(' ');
  return chars.length > limit ? `${summary} …` : summary;
}

/** 提取用户原始昵称字段（nick_name 优先，其次 name_show） */
export function rawNickname(user: Pick<NameableUser, 'nick_name' | 'name_show'> | null | undefined): string {
  if (!user) return '';
  return user.nick_name || user.name_show || '';
}

/** 判断用户原始昵称非空但视觉空白（纯隐形字符组成） */
export function hasInvisibleNickname(user: Pick<NameableUser, 'nick_name' | 'name_show'> | null | undefined): boolean {
  const raw = rawNickname(user);
  return raw.length > 0 && isVisuallyBlankName(raw);
}

function validNumericId(value: number | bigint | string | null | undefined): string {
  if (value === null || value === undefined || value === '') return '';
  const text = String(value).trim();
  if (!text || text === '0' || text === '-') return '';
  return text;
}

function plainPortrait(raw?: string | null): string {
  return (raw ?? '').split('?')[0].trim();
}

export function displayName(user: NameableUser | null | undefined): string {
  if (!user) return '未知用户';
  const rawNick = rawNickname(user);
  const invisible = rawNick.length > 0 && isVisuallyBlankName(rawNick);
  if (rawNick && !invisible) return rawNick.trim();

  const cleanUser = cleanRealUserName(user.user_name);
  if (cleanUser) return cleanUser;

  if (invisible) {
    const id = validNumericId(user.tieba_uid) || validNumericId(user.user_id);
    if (id) return `隐形昵称 · ID ${id}`;
    const p = plainPortrait(user.portrait);
    if (p) return `隐形昵称 · ${p.slice(0, 8)}`;
    return '隐形昵称';
  }

  const p = plainPortrait(user.portrait);
  return p ? `用户 ${p.slice(-6)}` : '未知用户';
}

/**
 * 楼中楼的正文常自带「回复 某某 ：」，界面已经单独显示了回复对象，去掉正文里重复的一份。
 * 正文里写的可能是用户名、界面显示的是昵称，所以不要求两边一致。
 */
export function stripReplyPrefix(content: string, replyTo: string | null): string {
  if (!replyTo) return content;
  const head = content.match(/^\s*回复\s*@?/);
  if (!head) return content;
  const rest = content.slice(head[0].length);
  if (rest.startsWith(replyTo)) {
    const colon = rest.slice(replyTo.length).match(/^\s*[:：]\s*/);
    if (colon) return rest.slice(replyTo.length + colon[0].length);
  }
  return rest.match(/^[^:：\n]{1,30}[:：]\s*([\s\S]*)$/)?.[1] ?? content;
}

/** 按最大余数法取整，保证各项百分比加起来正好是 100 */
export function wholePercents(values: readonly number[]): number[] {
  const total = values.reduce((sum, v) => sum + v, 0);
  if (total <= 0) return values.map(() => 0);
  const exact = values.map((v) => (v / total) * 100);
  const result = exact.map(Math.floor);
  let left = 100 - result.reduce((sum, v) => sum + v, 0);
  for (const { i } of exact.map((v, i) => ({ i, rest: v - Math.floor(v) })).sort((a, b) => b.rest - a.rest || a.i - b.i)) {
    if (left-- <= 0) break;
    result[i] += 1;
  }
  return result;
}

export const formatClock = (value: number | string | Date | null | undefined): string => {
  const d = value instanceof Date ? value : toDate(value);
  return d ? clock(d) : '';
};

export const formatClockWithSeconds = (value: number | string | Date | null | undefined): string => {
  const d = value instanceof Date ? value : toDate(value);
  return d ? `${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}` : '';
};

/** 「吧」字统一只在展示时补一次 */
export const forumTitle = (fname: string) => (fname.endsWith('吧') ? fname : `${fname}吧`);

/** 吧内等级胶囊配色：1-3 绿 / 4-9 蓝 / 10-15 金 / 16+ 红（样式见 app.css） */
export const levelTier = (level: number) =>
  `lv-diamond-${level >= 16 ? 'red' : level >= 10 ? 'gold' : level >= 4 ? 'blue' : 'green'}`;

/** 逗号、顿号、换行分隔的输入拆成去重列表 */
export function splitList(text: string): string[] {
  return [...new Set(text.split(/[\n,，、]+/).map((s) => s.trim()).filter(Boolean))];
}

export function newId(): string {
  // 局域网 http 地址下没有 crypto.randomUUID
  return typeof crypto.randomUUID === 'function'
    ? crypto.randomUUID()
    : Array.from(crypto.getRandomValues(new Uint8Array(16)), (b) => b.toString(16).padStart(2, '0')).join('');
}
