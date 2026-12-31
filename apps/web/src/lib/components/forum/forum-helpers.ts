import type { Forum, ForumNavTab } from '$lib/types';

export const MOD_SECTIONS = new Set(['blocks', 'appeals', 'keywords', 'logs', 'patrol', 'more']);

/** 贴吧的排序编号：0 回复，1 发布，2 热门/精选（5 为全站推荐流，不使用） */
export const VALID_SORTS = [0, 1, 2] as const;

export const BUILT_IN_TAB_NAMES = new Set(['全部', '最新', '热门', '精华', '精选', '看贴', '视频', '图文', '吧务', '直播']);

export function filterCustomNavTabs(rawTabs: ForumNavTab[] | undefined): ForumNavTab[] {
  if (!rawTabs?.length) return [];
  const out: ForumNavTab[] = [];
  const seen = new Set<string>();
  for (const t of rawTabs) {
    const name = t.tab_name.trim();
    if (!name || BUILT_IN_TAB_NAMES.has(name) || seen.has(name)) continue;
    seen.add(name);
    out.push(t);
    if (out.length >= 4) break;
  }
  return out;
}

export function normalizeForumSort(rawSort: number): number {
  return VALID_SORTS.includes(rawSort as (typeof VALID_SORTS)[number]) ? rawSort : 0;
}

export function isManagedForum(forum: Forum | undefined): boolean {
  return Boolean(forum && forum.bawu_role !== 'none');
}

export function buildForumMetaParts(
  forum: { member_num?: number; thread_num?: number; post_num?: number } | undefined,
  forumPreview: { member_num?: number; post_num?: number } | undefined,
  countText: (n: number) => string,
): string[] {
  const parts: string[] = [];
  const m = forum?.member_num || forumPreview?.member_num || 0;
  const p = forum?.thread_num || forum?.post_num || forumPreview?.post_num || 0;
  if (m > 0) parts.push(`关注 ${countText(m)}`);
  if (p > 0) parts.push(`贴子 ${countText(p)}`);
  return parts;
}
