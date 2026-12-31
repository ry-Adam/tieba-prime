import { getApiBaseUrl, mediaStreamUrl } from '../api';
import type { DesktopLink } from '../desktop-bridge';

export function safeHttpUrl(raw: string): string | null {
  try {
    const url = new URL(raw.trim());
    return url.protocol === 'http:' || url.protocol === 'https:' ? url.toString() : null;
  } catch {
    return null;
  }
}

const positiveInt = (value: string | null | undefined): number | undefined => {
  const n = Number(value);
  return value && /^\d+$/.test(value) && Number.isSafeInteger(n) && n > 0 ? n : undefined;
};

/** 识别贴吧网页链接，判断它指向帖子、贴吧还是用户 */
export function parseTiebaLink(raw: string): DesktopLink {
  const other: DesktopLink = { kind: 'other', url: raw };
  const safe = safeHttpUrl(raw);
  if (!safe) return other;
  const url = new URL(safe);
  if (url.hostname !== 'tieba.baidu.com' && !url.hostname.endsWith('.tieba.baidu.com')) return other;
  const params = url.searchParams;

  const tid = positiveInt(url.pathname.match(/^\/p\/(\d+)/)?.[1]) ?? positiveInt(params.get('kz'));
  if (tid) {
    const pid = positiveInt(params.get('pid')) ?? positiveInt(url.hash.slice(1));
    return { kind: 'thread', url: safe, tid, pid };
  }
  if (url.pathname.startsWith('/home/main') || url.pathname.startsWith('/i/')) {
    const portrait = params.get('id') ?? undefined;
    const userName = params.get('un') ?? undefined;
    if (portrait || userName) return { kind: 'user', url: safe, portrait, userName };
  }
  if (/^\/f\/?$/.test(url.pathname) && params.get('kw')) {
    return { kind: 'forum', url: safe, fname: params.get('kw')!.replace(/吧$/, '') };
  }
  return other;
}

/** 贴吧图床统一走 https；http 图片在安全页面里会被浏览器直接拦掉 */
export function imageUrl(raw: string | null | undefined): string {
  const src = raw?.trim() ?? '';
  if (src.startsWith('//')) return `https:${src}`;
  return /^http:\/\/[^/]*\.(baidu|bdimg|bdstatic|bcebos)\.com\//i.test(src) ? `https${src.slice(4)}` : src;
}

const AVATAR_PROXY_HOSTS = new Set(['himg.bdimg.com', 'gss0.bdstatic.com', 'tb.himg.baidu.com']);
const MEDIA_STREAM_HOST_SUFFIXES = ['baidu.com', 'bdstatic.com', 'bdimg.com', 'bcebos.com', 'tiebaimg.com'];
const PORTRAIT_ID_RE = /^[A-Za-z0-9._-]{4,128}$/;

/** 官方通知/卡片封面图：百度系图床走本地流式代理避免防盗链或直连失败，其余回退 imageUrl */
export function noticeImageProxyUrl(raw: string | null | undefined): string {
  const normalized = imageUrl(raw);
  if (!normalized) return '';
  try {
    const parsed = new URL(normalized);
    if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') return '';
    const host = parsed.hostname.toLowerCase();
    const isAllowed = MEDIA_STREAM_HOST_SUFFIXES.some(
      (suffix) => host === suffix || host.endsWith(`.${suffix}`),
    );
    return isAllowed ? mediaStreamUrl(normalized) : normalized;
  } catch {
    return normalized;
  }
}

/** 贴吧用户头像走本地缓存代理秒开；非贴吧头像回退到 imageUrl */
export function avatarProxyUrl(src: string | null | undefined, size = 36): string {
  const normalized = imageUrl(src);
  if (!normalized) return '';
  try {
    const parsed = new URL(normalized);
    if (!AVATAR_PROXY_HOSTS.has(parsed.hostname.toLowerCase())) return normalized;
    const match = parsed.pathname.match(/(?:^|\/)sys\/portraitn?\/item\/([^/?#]+)$/i);
    if (!match) return normalized;
    let rawId = match[1];
    try {
      rawId = decodeURIComponent(rawId);
    } catch {
      // 保留原始片段
    }
    const portrait = rawId.replace(/\.(?:jpe?g|png|webp|gif)$/i, '').trim();
    if (!PORTRAIT_ID_RE.test(portrait)) return normalized;
    const base = getApiBaseUrl().replace(/\/+$/, '');
    const tier = size <= 96 ? 'sm' : 'lg';
    return `${base}/api/media/avatar/${encodeURIComponent(portrait)}?size=${tier}`;
  } catch {
    return normalized;
  }
}

/** 名单类接口只给用户标识，头像地址按固定规则拼 */
export const portraitUrl = (portrait: string): string =>
  portrait ? `https://himg.bdimg.com/sys/portrait/item/${encodeURIComponent(portrait)}` : '';

export const webUrl = {
  home: 'https://tieba.baidu.com/',
  forum: (fname: string) => `https://tieba.baidu.com/f?kw=${encodeURIComponent(fname)}`,
  bawuIndex: (fname: string) =>
    `https://tieba.baidu.com/bawu2/platform/index?word=${encodeURIComponent(fname.trim().replace(/吧$/, ''))}`,
  thread: (tid: number, pid?: number | null) =>
    `https://tieba.baidu.com/p/${tid}${pid ? `?pid=${pid}#${pid}` : ''}`,
  user: (portrait: string) => `https://tieba.baidu.com/home/main?id=${encodeURIComponent(portrait)}`,
  search: (query: string) => `https://tieba.baidu.com/f/search/res?ie=utf-8&qw=${encodeURIComponent(query)}`,
  pmc: 'https://tieba.baidu.com/mo/q/pmc',
  privateMsg: 'https://tieba.baidu.com/im/pcmsg',
};

export type Intent =
  | { kind: 'thread'; tid: number; pid?: number }
  | { kind: 'forum'; fname: string }
  | { kind: 'user'; query: string; certain: boolean }
  | { kind: 'web'; url: string }
  | { kind: 'text'; text: string };

/** 万能直达框：判断粘进来的到底是什么 */
export function readIntent(raw: string): Intent | null {
  const text = raw.trim();
  if (!text) return null;
  // 口令常夹在一大段分享文案里，先把其中的链接挑出来
  const embedded = text.match(/https?:\/\/[^\s"'<>，。]+/)?.[0];
  if (embedded) {
    const link = parseTiebaLink(embedded);
    if (link.kind === 'thread' && link.tid) return { kind: 'thread', tid: link.tid, pid: link.pid };
    if (link.kind === 'forum' && link.fname) return { kind: 'forum', fname: link.fname };
    if (link.kind === 'user') return { kind: 'user', query: text, certain: true };
    // 只有链接本身时按网页打开；带文案的多半是分享口令，交给服务端解析
    if (embedded === text) return { kind: 'web', url: embedded };
    return { kind: 'user', query: text, certain: true };
  }
  if (/^tb\.1\.[\w.~-]+$/i.test(text)) return { kind: 'user', query: text, certain: true };
  if (/^\d{5,}$/.test(text)) return { kind: 'user', query: text, certain: true };
  if (/[#￥$].+[#￥$]/.test(text) || text.length > 40) return { kind: 'user', query: text, certain: true };
  return { kind: 'text', text };
}

export type TextPart = { text: string; href?: string };

/** 正文按链接切段；其余保持纯文本，由模板转义输出 */
export function linkify(text: string): TextPart[] {
  const parts: TextPart[] = [];
  let last = 0;
  for (const match of text.matchAll(/https?:\/\/[\w\-./?%&=+#:~@!$*;,]+/g)) {
    const href = safeHttpUrl(match[0]);
    if (!href) continue;
    if (match.index > last) parts.push({ text: text.slice(last, match.index) });
    parts.push({ text: match[0], href });
    last = match.index + match[0].length;
  }
  if (last < text.length) parts.push({ text: text.slice(last) });
  return parts;
}
