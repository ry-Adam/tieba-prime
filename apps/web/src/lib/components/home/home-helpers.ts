import type { HotTopicItem, PersonalizedFeedItem, PersonalizedFeedPage } from '$lib/types';
import { countText } from '$lib/utils/format';
import { loadScopedPref, saveScopedPref } from '$lib/utils/storage';

/** 帖子卡片由首页推荐流与热点话题页共用，点赞、关注状态也因此两边一致 */
export interface FeedCardOptions {
  /** 传入后右上角出现「×」 */
  onhide?: (item: PersonalizedFeedItem) => void;
  /** 第二行固定显示作者与时间，不显示吧的关注/贴子数 */
  byline?: boolean;
  /** 不显示热点上榜条（已经在话题页里时） */
  plain?: boolean;
}

export const MAX_IMAGES = 3;
export const HOT_STALE_MS = 5 * 60_000;
export const DISMISSED_KEY = 'home.dismissedTids';
export const MAX_DISMISSED = 200;
export const RANK_COLORS = [
  'text-[#d12f2f] dark:text-[#ff8a80]',
  'text-[#c2500c] dark:text-[#ffab70]',
  'text-[#a16207] dark:text-[#f5c451]',
];

/** 摘要里偶尔夹着视频页的裸链，对读者没有意义 */
export const cleanText = (text: string): string =>
  text.replace(/https?:\/\/[\w\-./?%&=+#:~@!$*;,]*movideo[\w\-./?%&=+#:~@!$*;,]*/gi, '').trim();

export function excerptOf(item: PersonalizedFeedItem): string {
  const excerpt = cleanText(item.excerpt);
  return excerpt.replace(/\s+/g, '') === cleanText(item.title).replace(/\s+/g, '') ? '' : excerpt;
}

export function forumStats(item: PersonalizedFeedItem): string {
  const parts: string[] = [];
  if (item.forum_member_num > 0) parts.push(`关注 ${countText(item.forum_member_num)}`);
  if (item.forum_post_num > 0) parts.push(`贴子 ${countText(item.forum_post_num)}`);
  return parts.join(' · ');
}

export function formatHotStats(topic: Pick<HotTopicItem, 'heat_score' | 'discuss_num'>): string {
  const heat = countText(topic.heat_score);
  const discuss = countText(topic.discuss_num);
  return heat === discuss ? `热度 ${heat}` : `热度 ${heat} · 讨论 ${discuss}`;
}

/** 卡片上的小按钮各管各的，点击不再往外传 */
export const tap = (run: () => void) => (event: MouseEvent) => {
  event.stopPropagation();
  run();
};

export function loadDismissedTids(scope: string): Set<number> {
  const raw = loadScopedPref<number[]>(scope, DISMISSED_KEY, []);
  const out = new Set<number>();
  for (const id of raw) {
    if (typeof id === 'number' && Number.isFinite(id)) out.add(id);
  }
  return out;
}

export function persistDismissedTids(scope: string, tids: Set<number>): void {
  saveScopedPref(scope, DISMISSED_KEY, [...tids].slice(-MAX_DISMISSED));
}

/** 同一批里偶尔有重复帖子，只留第一条，并过滤掉已隐藏的 tid */
export function dedupeFeedItems(items: PersonalizedFeedItem[], excluded: Iterable<number>): PersonalizedFeedItem[] {
  const seen = new Set(excluded);
  return items.filter((x) => !seen.has(x.tid) && Boolean(seen.add(x.tid)));
}

export function mergeFreshFeedItems(
  fresh: PersonalizedFeedPage,
  prevItems: PersonalizedFeedItem[],
): { items: PersonalizedFeedItem[]; lastSeenBoundaryTid: number | null; cached: PersonalizedFeedPage } {
  if (prevItems.length > 0 && fresh.items.length > 0) {
    const freshTids = new Set(fresh.items.map((x) => x.tid));
    const remainingOld = prevItems.filter((x) => !freshTids.has(x.tid));
    const hasNewAtTop = fresh.items.some((x) => !prevItems.some((p) => p.tid === x.tid));
    if (hasNewAtTop && remainingOld.length > 0) {
      const merged = [...fresh.items, ...remainingOld].slice(0, 120);
      return {
        items: merged,
        lastSeenBoundaryTid: remainingOld[0].tid,
        cached: { ...fresh, items: merged, has_more: true },
      };
    }
  }
  return {
    items: fresh.items,
    lastSeenBoundaryTid: null,
    cached: { ...fresh, has_more: true },
  };
}
