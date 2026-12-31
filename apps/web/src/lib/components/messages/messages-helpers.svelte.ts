import AtSign from 'lucide-svelte/icons/at-sign';
import Bell from 'lucide-svelte/icons/bell';
import CircleAlert from 'lucide-svelte/icons/circle-alert';
import Megaphone from 'lucide-svelte/icons/megaphone';
import MessageCircle from 'lucide-svelte/icons/message-circle';
import MessageSquareMore from 'lucide-svelte/icons/message-square-more';
import ShieldCheck from 'lucide-svelte/icons/shield-check';
import ThumbsUp from 'lucide-svelte/icons/thumbs-up';
import UserPlus from 'lucide-svelte/icons/user-plus';
import { errorText } from '$lib/api';
import type { Forum, OfficialNoticeItem, TiebaAgreeItem } from '$lib/types';
import { formatClock, toDate } from '$lib/utils/format';

export type Notice = OfficialNoticeItem;
export type FeedKey = 'agree' | 'replies' | 'mentions' | 'fans';
export type NoticeKey = 'official' | 'bazhu' | 'broadcast' | 'feedback';
export type Category = FeedKey | NoticeKey | 'private';

/** 超过这个时间再打开页面，自动静默补拉一次 */
export const STALE_MS = 2 * 60_000;

export interface FeedPage<T> {
  items: T[];
  has_more: boolean;
  page?: number;
}

/** 每一类消息的列表状态（下拉刷新、加载更多、防竞态） */
export class MessageFeed<T> {
  items = $state<T[]>([]);
  page = $state(1);
  hasMore = $state(false);
  loaded = $state(false);
  loading = $state(false);
  loadingMore = $state(false);
  error = $state<string | null>(null);
  private seq = 0;

  constructor(
    private readonly keyOf: (item: T) => string,
    private readonly fetcher: (accountId: string, page: number, force: boolean) => Promise<FeedPage<T>>,
    private readonly cached?: (accountId: string) => FeedPage<T> | null | undefined,
  ) {}

  get busy() {
    return this.loading && this.items.length === 0;
  }

  hydrate(accountId: string) {
    if (this.items.length > 0) return;
    const hit = this.cached?.(accountId);
    if (!hit) return;
    this.items = hit.items;
    this.hasMore = hit.has_more;
    this.page = hit.page ?? 1;
    this.loaded = true;
  }

  reset() {
    this.seq += 1;
    this.items = [];
    this.page = 1;
    this.hasMore = false;
    this.loaded = false;
    this.loading = false;
    this.loadingMore = false;
    this.error = null;
  }

  async load(accountId: string, nextPage = 1, force = false) {
    const mine = ++this.seq;
    const first = nextPage === 1;
    if (first) {
      if (!force) this.hydrate(accountId);
      this.loading = true;
      this.error = null;
    } else {
      this.loadingMore = true;
    }
    try {
      const res = await this.fetcher(accountId, nextPage, force);
      if (mine !== this.seq) return;
      if (first) {
        this.items = res.items;
      } else {
        const seen = new Set(this.items.map(this.keyOf));
        this.items = [...this.items, ...res.items.filter((x) => !seen.has(this.keyOf(x)))];
      }
      this.page = res.page ?? nextPage;
      this.hasMore = res.has_more;
      this.loaded = true;
    } catch (e) {
      if (mine !== this.seq) return;
      this.error = errorText(e);
    } finally {
      if (mine === this.seq) {
        this.loading = false;
        this.loadingMore = false;
      }
    }
  }
}

export const CATEGORY: Record<Category, { label: string; icon: typeof Bell; tone: string }> = {
  agree: { label: '点赞', icon: ThumbsUp, tone: 'bg-[#f45f6c]/12 text-[#e04856]' },
  replies: { label: '回复我的', icon: MessageCircle, tone: 'bg-[#2b8cff]/12 text-[#2b8cff]' },
  mentions: { label: '@ 我的', icon: AtSign, tone: 'bg-[#26a67a]/12 text-[#1f946c]' },
  fans: { label: '新增粉丝', icon: UserPlus, tone: 'bg-[#f09b2c]/14 text-[#d88212]' },
  private: { label: '私信', icon: MessageSquareMore, tone: 'bg-[#2b8cff]/12 text-[#2b8cff]' },
  official: { label: '系统通知', icon: Bell, tone: 'bg-[#2b8cff]/12 text-[#2b8cff]' },
  bazhu: { label: '吧主通知', icon: ShieldCheck, tone: 'bg-[#26a67a]/12 text-[#1f946c]' },
  broadcast: { label: '吧广播', icon: Megaphone, tone: 'bg-[#8b6cf0]/12 text-[#7454dc]' },
  feedback: { label: '审核与反馈', icon: CircleAlert, tone: 'bg-[#f09b2c]/14 text-[#d88212]' },
};

export const INTERACTIONS: FeedKey[] = ['agree', 'replies', 'mentions', 'fans'];

export const isFeed = (key: Category): key is FeedKey =>
  key === 'agree' || key === 'replies' || key === 'mentions' || key === 'fans';

export const noticeSeenKey = (n: Notice) => (n.id.startsWith('local:') ? `${n.id}|${n.content}` : n.id);

export function readSeen(scope: string): Record<string, string> {
  try {
    const parsed: unknown = JSON.parse(localStorage.getItem(`tp.msgSeen.${scope}`) ?? '{}');
    return parsed && typeof parsed === 'object' ? (parsed as Record<string, string>) : {};
  } catch {
    return {};
  }
}

export function writeSeen(scope: string, next: Record<string, string>) {
  try {
    localStorage.setItem(`tp.msgSeen.${scope}`, JSON.stringify(next));
  } catch {
    // 忽略无痕模式或配额限制
  }
}

export function readSeenNotices(scope: string): Record<NoticeKey, string[]> {
  const empty: Record<NoticeKey, string[]> = { official: [], bazhu: [], broadcast: [], feedback: [] };
  try {
    const raw = localStorage.getItem(`tp.msgSeen.${scope}.notices`);
    if (raw) {
      const parsed: unknown = JSON.parse(raw);
      if (parsed && typeof parsed === 'object') {
        const obj = parsed as Record<string, unknown>;
        return {
          official: Array.isArray(obj.official) ? obj.official.filter((x): x is string => typeof x === 'string') : [],
          bazhu: Array.isArray(obj.bazhu) ? obj.bazhu.filter((x): x is string => typeof x === 'string') : [],
          broadcast: Array.isArray(obj.broadcast) ? obj.broadcast.filter((x): x is string => typeof x === 'string') : [],
          feedback: Array.isArray(obj.feedback) ? obj.feedback.filter((x): x is string => typeof x === 'string') : [],
        };
      }
    }
    const parsed: unknown = JSON.parse(localStorage.getItem(`tp.msgSeen.${scope}.official`) ?? '[]');
    if (Array.isArray(parsed)) {
      empty.official = parsed.filter((x): x is string => typeof x === 'string');
    }
  } catch {
    // ignore
  }
  return empty;
}

export function writeSeenNotices(scope: string, next: Record<NoticeKey, string[]>) {
  try {
    localStorage.setItem(`tp.msgSeen.${scope}.notices`, JSON.stringify(next));
  } catch {
    // ignore
  }
}

export function readSeenAppealsSig(scope: string): string {
  try {
    return localStorage.getItem(`tp.msgSeen.${scope}.appealsSig`) ?? '';
  } catch {
    return '';
  }
}

export function writeSeenAppealsSig(scope: string, sig: string) {
  try {
    localStorage.setItem(`tp.msgSeen.${scope}.appealsSig`, sig);
  } catch {
    // ignore
  }
}

export function computeAppealsSig(
  reminders: Array<{ fid: number; pending_appeals: number | null }>,
): string {
  return reminders
    .filter((f) => (f.pending_appeals ?? 0) > 0)
    .map((f) => `${f.fid}:${f.pending_appeals ?? 0}`)
    .sort()
    .join(',');
}

export function agreeActionLabel(item: TiebaAgreeItem): string {
  const isComment = (item.pid ?? 0) > 0;
  const label = isComment ? '回复' : '帖子';
  return item.agree_type === 1 || !item.agree_type ? `赞了你的${label}` : `互动了你的${label}`;
}

export function noticeTime(value: string): string {
  const d = toDate(value);
  if (!d) return '';
  const now = new Date();
  const yesterday = new Date(now.getFullYear(), now.getMonth(), now.getDate() - 1);
  if (d.toDateString() === now.toDateString()) return formatClock(d);
  if (d.toDateString() === yesterday.toDateString()) return `昨天 ${formatClock(d)}`;
  const day = `${d.getMonth() + 1}月${d.getDate()}日 ${formatClock(d)}`;
  return d.getFullYear() === now.getFullYear() ? day : `${d.getFullYear()}年${day}`;
}

export function isKeywordIdentifyNotice(n: Notice, link: string | null): boolean {
  const text = `${n.title} ${n.content}`;
  return (
    text.includes('关键词识别') ||
    text.includes('关键词审核') ||
    text.includes('关键词拦截') ||
    text.includes('命中关键词') ||
    text.includes('待审列表') ||
    text.includes('待审队列') ||
    Boolean(link && /\/(bawu2|bawu)\/.*keyword|keyword_?list|pending/i.test(link))
  );
}

export function resolveNoticeForum(
  n: Notice,
  forums: Forum[],
  managedForums: Forum[],
  link: string | null,
): { fid: number; fname: string; managed?: Forum } | null {
  if (n.fid > 0) {
    const f = forums.find((x) => x.fid === n.fid);
    const fname = n.forum_name || f?.fname || '';
    return { fid: n.fid, fname, managed: f && f.bawu_role !== 'none' ? f : undefined };
  }
  const cleanName = n.forum_name.replace(/吧$/, '').trim();
  if (cleanName) {
    const f = forums.find((x) => x.fname.replace(/吧$/, '') === cleanName);
    if (f) return { fid: f.fid, fname: f.fname, managed: f.bawu_role !== 'none' ? f : undefined };
  }
  const text = `${n.title} ${n.content}`;
  const kwMatch = text.match(/「([^」]{1,30}?)吧?」|“([^”]{1,30}?)吧?”|"([^"]{1,30}?)吧?"|([\u4e00-\u9fa5A-Za-z0-9_]{1,24})吧/);
  const guessed = (kwMatch?.[1] || kwMatch?.[2] || kwMatch?.[3] || kwMatch?.[4] || '').replace(/吧$/, '').trim();
  if (guessed) {
    const f = forums.find((x) => x.fname.replace(/吧$/, '') === guessed);
    if (f) return { fid: f.fid, fname: f.fname, managed: f.bawu_role !== 'none' ? f : undefined };
  }
  if (link) {
    try {
      const u = new URL(link);
      const kw = u.searchParams.get('word') || u.searchParams.get('kw') || '';
      if (kw) {
        const cleanKw = kw.replace(/吧$/, '').trim();
        const f = forums.find((x) => x.fname.replace(/吧$/, '') === cleanKw);
        if (f) return { fid: f.fid, fname: f.fname, managed: f.bawu_role !== 'none' ? f : undefined };
      }
    } catch {
      // ignore
    }
  }
  if (managedForums.length === 1) {
    const f = managedForums[0];
    return { fid: f.fid, fname: f.fname, managed: f };
  }
  return null;
}

export function timeAgoText(val: number | string): string {
  if (!val) return '';
  const d = typeof val === 'number' ? new Date(val > 1e12 ? val : val * 1000) : new Date(val);
  if (Number.isNaN(d.getTime())) return '';
  const diff = Math.floor((Date.now() - d.getTime()) / 1000);
  if (diff < 60) return '刚刚';
  if (diff < 3600) return `${Math.floor(diff / 60)}分钟前`;
  if (diff < 86400) return `${Math.floor(diff / 3600)}小时前`;
  return `${d.getMonth() + 1}月${d.getDate()}日`;
}
