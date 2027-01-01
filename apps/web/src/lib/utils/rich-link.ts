/**
 * 正文链接切分、站内链接展示文案与帖子标题解析器。
 * 纯逻辑、仅类型依赖，可直接用 node --test 覆盖。
 */
import type { ParsedTiebaTarget } from './tieba-link';

export type TextPart = { text: string; href?: string; label?: string };

/** 后端在「贴吧站内链接自带的标题」前插入的不可见分隔符（见 crates/tieba parse/thread.rs） */
export const LINK_LABEL_MARK = '\u2063';

// 允许查询值里直接写中文（如 /f?kw=原神），否则链接会在中文处截断、被误判为站外链接
const URL_CHAR = String.raw`(?:[\w\-./?%&=+#:~@!$*;,]|(?<=[?&](?:kw|word|un)=[^\s&#()]*)\p{Script=Han})`;
const BARE_HOSTS = String.raw`(?:(?:c\.|www\.|m\.)?tieba\.baidu\.com|tiebac\.baidu\.com|(?:www\.|m\.)?tieba\.com|jump2?\.bdimg\.com)`;
const URL_SOURCE = String.raw`(?:(?:https?|tiebaprime):\/\/|(?<![\w./@:\-])(?=${BARE_HOSTS}\/))${URL_CHAR}+`;
const LINK_RE = new RegExp(
  String.raw`(?:(?:${LINK_LABEL_MARK}([^${LINK_LABEL_MARK}\n]+?)|网页链接) \((${URL_SOURCE})\))|(${URL_SOURCE})`,
  'gu',
);

export const stripLinkMarks = (text: string): string => text.replaceAll(LINK_LABEL_MARK, '');

function toHref(raw: string): string | null {
  try {
    const url = new URL(/^[a-z]+:\/\//i.test(raw) ? raw : `https://${raw}`);
    return ['http:', 'https:', 'tiebaprime:'].includes(url.protocol) ? url.toString() : null;
  } catch {
    return null;
  }
}

/** 正文按链接切段；其余保持纯文本，由模板转义输出 */
export function linkify(text: string): TextPart[] {
  const parts: TextPart[] = [];
  let last = 0;
  const pushText = (end: number) => {
    const plain = stripLinkMarks(text.slice(last, end));
    if (plain) parts.push({ text: plain });
  };
  for (const match of text.matchAll(LINK_RE)) {
    const raw = match[2] ?? match[3];
    const href = toHref(raw);
    if (!href) continue;
    pushText(match.index);
    const label = match[1]?.trim();
    parts.push(label ? { text: raw, href, label } : { text: raw, href });
    last = match.index + match[0].length;
  }
  pushText(text.length);
  return parts;
}

export type LinkView = {
  kind: 'thread' | 'forum' | 'user' | 'other';
  text: string;
  /** 仅当需要按帖子号补查标题时给出 */
  lookupTid?: number;
};

const isGenericLabel = (label: string) =>
  /^(?:网页链接|链接|查看链接|点击查看)$/.test(label) || /https?:\/\/|tieba\.(?:baidu\.)?com/i.test(label);

/** 站内链接的展示文案；parsed 为 null 表示站外链接 */
export function describeLink(
  parsed: ParsedTiebaTarget | null,
  raw: string,
  label?: string,
): LinkView | null {
  if (!parsed) return null;
  const given = label && !isGenericLabel(label) ? label : undefined;
  switch (parsed.kind) {
    case 'thread':
      return given
        ? { kind: 'thread', text: given }
        : { kind: 'thread', text: `贴子 #${parsed.tid}`, lookupTid: parsed.tid };
    case 'forum':
      return { kind: 'forum', text: parsed.kw ? `${parsed.kw}吧` : (given ?? '贴吧链接') };
    case 'user':
      return { kind: 'user', text: parsed.username ? `@${parsed.username}` : (given ?? '用户主页') };
    default:
      return { kind: 'other', text: given ?? raw };
  }
}

export interface TitleResolverOptions {
  concurrency?: number;
  /** 滑动时间窗内最多发起的查询数 */
  maxPerWindow?: number;
  windowMs?: number;
  failureTtlMs?: number;
  cacheSize?: number;
  now?: () => number;
}

/** 按 tid 缓存 + 在途去重 + 并发与频次限制；任何失败都回落为 null，不向外抛 */
export function createTitleResolver(
  fetchTitle: (tid: number) => Promise<string>,
  {
    concurrency = 2,
    maxPerWindow = 20,
    windowMs = 60_000,
    failureTtlMs = 10 * 60_000,
    cacheSize = 500,
    now = Date.now,
  }: TitleResolverOptions = {},
) {
  const titles = new Map<number, string>();
  const failed = new Map<number, number>();
  const pending = new Map<number, Promise<string | null>>();
  const queue: (() => void)[] = [];
  let started: number[] = [];
  let active = 0;

  const pump = () => {
    while (active < concurrency && queue.length) queue.shift()!();
  };

  const run = async (tid: number): Promise<string | null> => {
    const at = now();
    started = started.filter((t) => at - t < windowMs);
    // 超额时直接放弃且不记失败，下次进入视口再试
    if (started.length >= maxPerWindow) return null;
    started.push(at);
    try {
      const title = (await fetchTitle(tid)).trim();
      if (title) {
        titles.set(tid, title);
        if (titles.size > cacheSize) titles.delete(titles.keys().next().value!);
        return title;
      }
    } catch {
      // 帖子已删、无权限或网络错误：保留占位文案
    }
    failed.set(tid, now());
    return null;
  };

  return {
    peek: (tid: number): string | undefined => titles.get(tid),
    resolve(tid: number): Promise<string | null> {
      const cached = titles.get(tid);
      if (cached) return Promise.resolve(cached);
      const failedAt = failed.get(tid);
      if (failedAt !== undefined && now() - failedAt < failureTtlMs) return Promise.resolve(null);
      let job = pending.get(tid);
      if (!job) {
        job = new Promise<string | null>((done) => {
          queue.push(() => {
            active += 1;
            void run(tid).then((title) => {
              active -= 1;
              pending.delete(tid);
              done(title);
              pump();
            });
          });
        });
        pending.set(tid, job);
        pump();
      }
      return job;
    },
  };
}
