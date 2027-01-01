import type { OfficialNoticeItem as Notice, ForumAppealReminder } from '../types';

export type NoticeKey = 'official' | 'bazhu' | 'broadcast' | 'feedback';
type AppealCounts = Record<number, number>;

export const noticeSeenKey = (n: Notice) => (n.id.startsWith('local:') ? `${n.id}|${n.content}` : n.id);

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

function readSeenAppealsSig(scope: string): string {
  try {
    return localStorage.getItem(`tp.msgSeen.${scope}.appealsSig`) ?? '';
  } catch {
    return '';
  }
}

export function readAppealBaseline(scope: string): AppealCounts {
  const counts: AppealCounts = {};
  for (const entry of readSeenAppealsSig(scope).split(',')) {
    const [fid, count] = entry.split(':').map(Number);
    if (fid > 0 && count > 0) counts[fid] = count;
  }
  return counts;
}

export function saveAppealBaseline(scope: string, counts: AppealCounts): void {
  try {
    localStorage.setItem(
      `tp.msgSeen.${scope}.appealsSig`,
      Object.entries(counts).filter(([, count]) => count > 0).map(([fid, count]) => `${fid}:${count}`).join(','),
    );
  } catch {
    // ignore
  }
}

export function unreadBazhuCount(
  notices: Notice[], reminders: ForumAppealReminder[], seen: string[], baseline: AppealCounts,
): number {
  const seenSet = new Set(seen);
  const unreadNotices = notices.filter((notice) =>
    notice.category === 'bazhu' && notice.unread && !notice.id.startsWith('local:appeal:') &&
    !seenSet.has(noticeSeenKey(notice)),
  );
  const coveredAppeals = new Set(unreadNotices.filter((notice) =>
    `${notice.title} ${notice.content}`.includes('申诉'),
  ).map((notice) => notice.fid));
  const pending = reminders.reduce((count, { fid, pending_appeals }) =>
    count + (coveredAppeals.has(fid) ? 0 : Math.max(0, (pending_appeals ?? 0) - (baseline[fid] ?? 0))), 0);
  return unreadNotices.length + pending;
}

export function updateAppealBaseline(
  baseline: AppealCounts, reminders: ForumAppealReminder[], markRead = false,
): AppealCounts {
  const next = { ...baseline };
  for (const { fid, pending_appeals } of reminders) {
    if (pending_appeals === null) continue;
    const count = markRead ? pending_appeals : Math.min(pending_appeals, baseline[fid] ?? 0);
    if (count > 0) next[fid] = count;
    else delete next[fid];
  }
  return next;
}
