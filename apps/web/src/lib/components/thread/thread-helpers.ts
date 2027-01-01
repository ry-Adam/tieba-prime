import type { ThreadPostSort } from '$lib/api';
import type { ReplyTarget } from '$lib/components/browse/ReplyComposerSheet.svelte';
import type { Account, AuthorBrief, PostItem, ThreadDetail, VideoMedia } from '$lib/types';
import { displayName } from '$lib/utils/format';

/** 贴吧每页固定 30 楼，用来把「第几楼」换算成页码 */
export const FLOORS_PER_PAGE = 30;

export interface OfflineSnapshotMeta {
  last_synced_at: string;
  last_synced_floor: number;
  last_synced_page: number;
}

export interface FailedReplyState {
  target: ReplyTarget;
  content: string;
  error: string;
}

export function replyTargetKey(tid: number, target: ReplyTarget): string {
  return `${tid}:${target.mode}:${target.pid ?? 0}:${target.replyUid ?? 0}`;
}

export function isEditable(el: EventTarget | null): boolean {
  if (!(el instanceof HTMLElement)) return false;
  if (el.isContentEditable) return true;
  const tag = el.tagName;
  return tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT';
}

export function parseFloorQuery(query: string): number | null {
  const floorNum = query.trim().match(/^#?(\d+)楼?$/)?.[1];
  return floorNum ? Number(floorNum) : null;
}

export function filterAndSortPosts(
  list: PostItem[],
  opts: { sort?: ThreadPostSort; reverse?: boolean; searchQuery: string },
): PostItem[] {
  const sort: ThreadPostSort = opts.sort ?? (opts.reverse ? 'desc' : 'asc');
  const sorted =
    sort !== 'desc' || list.length < 2
      ? list
      : list[0].floor < list[list.length - 1].floor
        ? [...list].sort((a, b) => b.floor - a.floor)
        : list;
  const q = opts.searchQuery.trim().toLowerCase();
  if (!q) return sorted;
  const floorNum = q.match(/^#?(\d+)楼?$/)?.[1];
  if (floorNum) {
    const f = Number(floorNum);
    return sorted.filter((p) => p.floor === f);
  }
  return sorted.filter(
    (p) =>
      p.content.toLowerCase().includes(q) ||
      displayName(p.author).toLowerCase().includes(q) ||
      p.comments.some((c) => c.content.toLowerCase().includes(q)),
  );
}

export function collectOpVideos(
  detailVideo: VideoMedia | null | undefined,
  opPostVideos: VideoMedia[] | undefined,
): VideoMedia[] {
  const out: VideoMedia[] = [];
  const seen = new Set<string>();
  const add = (v: VideoMedia | null | undefined) => {
    if (!v) return;
    const key = v.url.trim();
    if (!key || seen.has(key)) return;
    seen.add(key);
    out.push(v);
  };
  add(detailVideo);
  if (opPostVideos) {
    for (const v of opPostVideos) add(v);
  }
  return out;
}

export function buildSelfAuthor(acc: Account | null | undefined): AuthorBrief {
  return {
    portrait: acc?.portrait ?? '',
    user_id: acc?.user_id ?? 0,
    tieba_uid: acc?.tieba_uid ?? 0,
    user_name: acc?.user_name ?? '',
    nick_name: acc?.nick_name || acc?.label || acc?.user_name || '我',
    avatar_url: acc?.avatar_url ?? '',
    level: 0,
    ip_location: '',
    is_bawu: false,
    local_note: null,
  };
}

export function resolveCurrentVisibleFloor(scroller: HTMLElement | undefined): number {
  if (!scroller) return 1;
  const cards = scroller.querySelectorAll<HTMLElement>('[data-floor]');
  const viewTop = scroller.getBoundingClientRect().top + 96;
  let currentFloor = 0;
  for (const el of cards) {
    if (el.getBoundingClientRect().top <= viewTop) {
      currentFloor = Math.max(currentFloor, Number(el.dataset.floor) || 0);
    }
  }
  return Math.max(1, currentFloor);
}

export function isValidArchivedThread(
  archived:
    | {
        last_synced_at?: string | null;
        detail?: ThreadDetail | null;
      }
    | null
    | undefined,
  tid: number,
): boolean {
  return (
    Boolean(archived?.last_synced_at) &&
    archived?.detail?.thread?.tid === tid &&
    Array.isArray(archived?.detail?.posts) &&
    archived.detail.posts.length > 0
  );
}

/** 记下当前滚动位置；返回的函数回答「之后滚动位置是否被挪动过」 */
export function watchScrollMoved(getScroller: () => { scrollTop: number } | undefined): () => boolean {
  const start = getScroller()?.scrollTop ?? 0;
  return () => Math.abs((getScroller()?.scrollTop ?? start) - start) > 1;
}
