import type { ForumSearchPostItem, ThreadSearchResultItem, UserSearchItem } from '$lib/types';
import { displayName } from '$lib/utils/format';
import { userMatchKind } from '$lib/utils/labels';
import { loadScopedPref, saveScopedPref } from '$lib/utils/storage';

export type SearchTab = 'all' | 'forums' | 'posts' | 'users';
export type PostSort = 'time' | 'relevance';

export interface SearchPostRow {
  key: string;
  tid: number;
  fid: number;
  fname: string;
  pid: number | null;
  cid: number | null;
  title: string;
  content: string;
  author_name: string;
  author_portrait: string;
  create_time: number;
  is_reply: boolean;
  reply_num: number | null;
}

export interface HighlightSegment {
  text: string;
  hit: boolean;
}

export const HISTORY_KEY = 'search.history.v1';
export const HISTORY_LEGACY_KEYS = ['tieba_prime_search_history_v1'] as const;
export const HISTORY_MAX = 12;

export const SEARCH_TABS: ReadonlyArray<{ id: SearchTab; label: string }> = [
  { id: 'all', label: '综合' },
  { id: 'forums', label: '吧' },
  { id: 'posts', label: '贴' },
  { id: 'users', label: '人' },
];

export const MATCH_RANK: Record<string, number> = {
  exact: 0,
  nickname_exact: 0,
  tieba_uid: 1,
  portrait: 1,
  note_alias: 2,
  former_nickname: 2,
  local_alias: 2,
  fuzzy: 3,
};

export function userMatchBadge(user: UserSearchItem): { label: string; tone: 'success' | 'warn' | 'info' } | null {
  const src = user.match_source?.trim();
  if (src === 'nickname_exact') return { label: '昵称匹配', tone: 'success' };
  if (src === 'exact' || user.match_kind === 'exact') return { label: '精确匹配', tone: 'success' };
  if (src === 'former_nickname') return { label: '曾用昵称', tone: 'warn' };
  if (src === 'note_alias') return { label: '备注命中', tone: 'info' };
  if (src === 'fuzzy') return null;
  if (user.match_kind === 'tieba_uid' || user.match_kind === 'portrait') {
    const meta = userMatchKind[user.match_kind];
    return meta ? { label: meta.label, tone: 'info' } : null;
  }
  if (user.match_kind === 'local_alias') return { label: '曾用昵称', tone: 'warn' };
  return null;
}

export function userTitle(user: UserSearchItem): string {
  return displayName(user);
}

export function sortUsersByMatch(items: UserSearchItem[]): UserSearchItem[] {
  return items
    .map((item, idx) => ({
      item,
      idx,
      rank: MATCH_RANK[item.match_source?.trim() ?? ''] ?? MATCH_RANK[item.match_kind] ?? 3,
    }))
    .sort((a, b) => a.rank - b.rank || a.idx - b.idx)
    .map((entry) => entry.item);
}

export function loadSearchHistory(scopeKey: string): string[] {
  const parsed = loadScopedPref<unknown[]>(scopeKey, HISTORY_KEY, [], HISTORY_LEGACY_KEYS);
  if (!Array.isArray(parsed)) return [];
  const seen = new Set<string>();
  const out: string[] = [];
  for (const item of parsed) {
    if (typeof item !== 'string') continue;
    const clean = item.trim();
    if (!clean || seen.has(clean.toLowerCase())) continue;
    seen.add(clean.toLowerCase());
    out.push(clean);
    if (out.length >= HISTORY_MAX) break;
  }
  return out;
}

export function saveSearchHistory(list: string[], scopeKey: string) {
  saveScopedPref(scopeKey, HISTORY_KEY, list);
}

export function appendHistoryItem(history: string[], query: string): string[] {
  const q = query.trim();
  if (!q) return history;
  return [q, ...history.filter((item) => item.toLowerCase() !== q.toLowerCase())].slice(0, HISTORY_MAX);
}

function escapeRegExp(s: string): string {
  return s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

/** 纯安全数组切分高亮，绝不使用 HTML 拼接 */
export function highlightParts(text: string, keyword: string): HighlightSegment[] {
  if (!text) return [];
  const q = keyword.trim();
  if (!q) return [{ text, hit: false }];
  const re = new RegExp(escapeRegExp(q), 'gi');
  const out: HighlightSegment[] = [];
  let last = 0;
  let match: RegExpExecArray | null;
  while ((match = re.exec(text)) !== null) {
    if (match[0].length === 0) {
      re.lastIndex += 1;
      continue;
    }
    if (match.index > last) {
      out.push({ text: text.slice(last, match.index), hit: false });
    }
    out.push({ text: match[0], hit: true });
    last = match.index + match[0].length;
  }
  if (last < text.length) {
    out.push({ text: text.slice(last), hit: false });
  }
  return out.length > 0 ? out : [{ text, hit: false }];
}

export function normalizeForumKey(name: string): string {
  return name.trim().replace(/吧$/, '').toLowerCase();
}

export function formatTbAge(raw: string): string {
  const t = raw.trim();
  if (!t) return '';
  return t.endsWith('年') ? `吧龄 ${t}` : `吧龄 ${t}年`;
}

export function fromForumPost(item: ForumSearchPostItem): SearchPostRow {
  const isReply = item.is_floor || item.is_reply;
  return {
    key: `p-${item.tid}-${item.pid ?? 0}-${item.cid ?? 0}`,
    tid: item.tid,
    fid: item.fid,
    fname: item.fname,
    pid: item.pid || null,
    cid: item.cid ?? null,
    title: item.title,
    content: item.content,
    author_name: item.author_name,
    author_portrait: item.author_portrait,
    create_time: item.create_time,
    is_reply: isReply,
    reply_num: null,
  };
}

export function fromThreadHit(item: ThreadSearchResultItem): SearchPostRow {
  return {
    key: `t-${item.tid}`,
    tid: item.tid,
    fid: item.fid,
    fname: item.fname,
    pid: null,
    cid: null,
    title: item.title,
    content: item.snippet,
    author_name: item.author_name,
    author_portrait: item.author_portrait,
    create_time: item.created_at,
    is_reply: false,
    reply_num: item.reply_num > 0 ? item.reply_num : null,
  };
}
