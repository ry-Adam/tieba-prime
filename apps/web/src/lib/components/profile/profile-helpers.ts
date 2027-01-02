import { copyText, openWebUrl } from '$lib/actions';
import type { UserSeed } from '$lib/stores/data.svelte';
import type { MenuItem } from '$lib/stores/ui.svelte';
import type {
  Account,
  AuditEvent,
  ContentSnapshot,
  UserCard,
  UserDossier,
  UserSearchItem,
} from '$lib/types';
import { dedupeBy } from '$lib/utils/dedupe';
import { toDate } from '$lib/utils/format';
import { portraitUrl } from '$lib/utils/links';
import { isImeComposing } from '$lib/utils/keyboard';
import { webUrl } from '$lib/utils/links';
import Copy from 'lucide-svelte/icons/copy';
import Globe from 'lucide-svelte/icons/globe';
import Link from 'lucide-svelte/icons/link';

export type ProfileTab = 'posts' | 'forums' | 'analysis' | 'mod';
export type ProfileRelationKind = 'follows' | 'fans';
export type ProfileInitialTab = ProfileTab | ProfileRelationKind | 'note';
export type PostFilter = 'all' | 'thread' | 'reply';

export function resolveProfileInitialTarget(
  want: ProfileInitialTab | null | undefined,
): { tab: ProfileTab; relationSubpage: ProfileRelationKind | null } {
  if (want === 'follows' || want === 'fans') {
    return { tab: 'posts', relationSubpage: want };
  }
  if (want === 'note') {
    return { tab: 'mod', relationSubpage: null };
  }
  return { tab: want ?? 'posts', relationSubpage: null };
}

export interface FollowedForum {
  fid: number;
  fname: string;
  avatar: string;
  level: number;
}

export const BAN_ACTIONS = new Set(['block_user', 'unblock_user', 'add_loop_ban', 'create_loop_ban']);

export const iconButton =
  'flex size-9 shrink-0 items-center justify-center rounded-full text-ink-2 transition-colors hover:bg-hover hover:text-ink disabled:opacity-40 pointer-coarse:size-11';

export const statButton =
  'inline-flex items-center gap-1 text-ink-3 transition-colors hover:text-accent-text pointer-coarse:min-h-9';

export const tabClass = (on: boolean, compact = false) =>
  `relative flex ${compact ? 'h-9' : 'h-11'} shrink-0 items-center justify-center px-4 text-sm whitespace-nowrap transition-colors max-sm:min-w-fit max-sm:flex-1 max-sm:px-2 after:absolute after:bottom-0 after:left-1/2 after:h-0.5 after:w-7 after:-translate-x-1/2 after:rounded-full after:transition-colors ${
    on ? 'font-medium text-ink after:bg-accent' : 'text-ink-3 hover:text-ink'
  }`;

/** 去掉头像标识后面可能带上的查询参数，方便比对同一个人 */
export const plainPortrait = (value: string | null | undefined) => (value ?? '').split('?')[0].trim();

/** 判断查询串是否为裸贴吧 portrait（tb.1.xxx），加载态下避免直接展示成一大串出戏字符 */
export const isRawPortraitQuery = (value: string | null | undefined): boolean =>
  /^tb\.1\./i.test((value ?? '').trim());

export const bareName = (fname: string) => fname.trim().replace(/吧$/, '');

export const postKey = (item: ContentSnapshot) => `${item.tid}:${item.pid ?? 0}:${item.cid ?? 0}`;

export const timeOf = (item: ContentSnapshot) => toDate(item.created_at)?.getTime() ?? 0;

export function mergePosts(...groups: ContentSnapshot[][]): ContentSnapshot[] {
  const seen = new Map<string, ContentSnapshot>();
  for (const item of groups.flat()) if (!seen.has(postKey(item))) seen.set(postKey(item), item);
  return [...seen.values()].sort((a, b) => timeOf(b) - timeOf(a));
}

export const isReplyPost = (item: ContentSnapshot): boolean =>
  Boolean(item.cid) || /^回复\s*[：:]/.test(item.title) || (Boolean(item.pid) && item.floor !== 1);

export const userItemKey = (u: UserSearchItem) =>
  plainPortrait(u.portrait) || String(u.user_id || u.user_name);

export function buildSeedCard(seed: UserSeed): UserCard {
  return {
    user_id: 0,
    tieba_uid: 0,
    portrait: seed.portrait,
    user_name: seed.user_name ?? '',
    nick_name: seed.nick_name ?? '',
    avatar_url: seed.avatar_url || (isRawPortraitQuery(seed.portrait) ? portraitUrl(seed.portrait) : ''),
    intro: '',
    ip_location: seed.ip_location ?? '',
    tb_age: '',
    post_num: 0,
    fan_num: 0,
    follow_num: 0,
    like_forum_num: 0,
    total_agree_num: 0,
    is_followed: false,
    sex: 0,
    is_svip: seed.is_svip ?? false,
    is_hide_posts: false,
    local_note: seed.local_note ?? null,
    managed_forum_statuses: [],
    recent_posts: [],
    local_snapshots: [],
  };
}

/** 唯一标识优先逐项比对；昵称可以重名，不参与判断 */
export function isSameAccount(
  account: Account | null | undefined,
  card: UserCard | null,
  shownPortraitOrTarget: string,
  targetId: string,
): boolean {
  if (!account) return false;
  const mine = plainPortrait(account.portrait);
  const theirs = plainPortrait(shownPortraitOrTarget);
  if (mine && theirs === mine) return true;
  if (!card) return Boolean(account.user_name) && targetId === account.user_name;
  return (
    (account.user_id > 0 && card.user_id === account.user_id) ||
    (account.tieba_uid > 0 && card.tieba_uid === account.tieba_uid) ||
    (Boolean(account.user_name) && card.user_name === account.user_name)
  );
}

export function buildFollowedForums(params: {
  isSelf: boolean;
  signForums?: Array<{ fid: number; fname: string; avatar: string; user_level: number }>;
  boundForums: Array<{ fid: number; fname: string; avatar_url: string }>;
  dossier: UserDossier | null;
  lookupAvatar: (fid: number) => string;
}): FollowedForum[] {
  const { isSelf, signForums, boundForums, dossier, lookupAvatar } = params;
  const known = new Map<string, FollowedForum>();
  const add = (f: FollowedForum) => {
    const name = bareName(f.fname);
    if (!name || /^fid_\d+$/.test(name)) return;
    const old = known.get(name);
    known.set(name, {
      fid: old?.fid || f.fid,
      fname: name,
      avatar: old?.avatar || f.avatar || lookupAvatar(f.fid) || '',
      level: Math.max(old?.level ?? 0, f.level),
    });
  };
  if (isSelf) {
    for (const f of signForums ?? []) {
      add({ fid: f.fid, fname: f.fname, avatar: f.avatar, level: f.user_level });
    }
    for (const f of boundForums) {
      add({ fid: f.fid, fname: f.fname, avatar: f.avatar_url, level: 0 });
    }
  } else {
    for (const f of dossier?.forum_footprints ?? []) {
      if (f.is_follow === true) {
        add({ fid: f.fid, fname: f.fname, avatar: f.avatar_url, level: f.level });
      }
    }
  }
  return [...known.values()].sort((a, b) => b.level - a.level || a.fname.localeCompare(b.fname, 'zh-CN'));
}

export function filterUserBanLogs(banLogs: AuditEvent[], card: UserCard | null): AuditEvent[] {
  const names = new Set([card?.nick_name, card?.portrait].filter(Boolean));
  return dedupeBy(
    banLogs.filter(
      (log) =>
        BAN_ACTIONS.has(log.action) && names.has(log.target.split(':').slice(1).join(':').trim()),
    ),
    (log) => log.id,
  );
}

export function buildProfileMenuItems(
  card: UserCard,
  shownName: string,
  leaveFor: (go: () => void) => void,
): MenuItem[] {
  const { portrait, user_name } = card;
  const items: MenuItem[] = [];
  if (portrait) {
    items.push(
      { label: '复制主页链接', icon: Link, run: () => void copyText(webUrl.user(portrait), '主页链接已复制') },
      { label: '复制用户标识', icon: Copy, run: () => void copyText(portrait, '已复制用户标识') },
    );
  }
  if (user_name) {
    items.push({ label: '复制用户名', icon: Copy, run: () => void copyText(user_name, '用户名已复制') });
  }
  if (portrait) {
    items.push({
      label: '在贴吧网页版打开',
      icon: Globe,
      separated: true,
      run: () => leaveFor(() => openWebUrl(webUrl.user(portrait), undefined, shownName)),
    });
  }
  return items;
}

/** 格式化单吧封禁剩余时长（精确到天/小时/分钟，缺少秒级数据时回退剩余天数） */
export function formatBlockRemaining(status: {
  block_remaining_secs?: number | null;
  block_days_left?: number | null;
}): string {
  const secs = status.block_remaining_secs;
  if (typeof secs === 'number' && Number.isFinite(secs) && secs > 0) {
    const totalMins = Math.floor(secs / 60);
    const days = Math.floor(totalMins / (24 * 60));
    const hours = Math.floor((totalMins % (24 * 60)) / 60);
    const mins = totalMins % 60;
    if (days > 0) return hours > 0 ? `剩 ${days} 天 ${hours} 小时` : `剩 ${days} 天`;
    if (hours > 0) return mins > 0 ? `剩 ${hours} 小时 ${mins} 分` : `剩 ${hours} 小时`;
    return `剩 ${Math.max(1, mins)} 分钟`;
  }
  if (typeof status.block_days_left === 'number' && status.block_days_left > 0) {
    return `剩 ${status.block_days_left} 天`;
  }
  return '';
}

/** 格式化解封时间（本地 YYYY-MM-DD HH:mm） */
export function formatBlockEndTime(endTimeSec: number | null | undefined): string {
  if (typeof endTimeSec !== 'number' || !Number.isFinite(endTimeSec) || endTimeSec <= 0) return '';
  const d = new Date(endTimeSec * 1000);
  if (Number.isNaN(d.getTime())) return '';
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

/** 组织管理页封禁详情提示条文本 */
export function formatBlockDetailLine(status: {
  is_blocked: boolean;
  block_total_days?: number | null;
  block_remaining_secs?: number | null;
  block_days_left?: number | null;
  block_end_time?: number | null;
}): string | null {
  if (!status.is_blocked) return null;
  const parts: string[] = [];
  if (typeof status.block_total_days === 'number' && status.block_total_days > 0) {
    parts.push(`当前已封 ${status.block_total_days} 天`);
  } else {
    parts.push('当前处于封禁中');
  }
  const rem = formatBlockRemaining(status);
  if (rem) parts.push(`剩余 ${rem.replace(/^剩\s*/, '')}`);
  const endAt = formatBlockEndTime(status.block_end_time);
  if (endAt) parts.push(`预计 ${endAt} 解封`);
  return parts.join(' · ');
}

export function shouldIgnoreProfileEscape(
  ui: {
    assistantOpen: boolean;
    lightbox: unknown;
    asking: unknown;
    paletteOpen: boolean;
    deleting: unknown;
    sweeping: unknown;
    bindingForum: unknown;
    bumpTarget: unknown;
    loginDialog: unknown;
    inspectTarget: unknown;
    externalUrlRequest: unknown;
    fullscreenElement: unknown;
  },
  event: KeyboardEvent,
): boolean {
  return (
    Boolean(
      ui.assistantOpen ||
        ui.lightbox ||
        ui.asking ||
        ui.paletteOpen ||
        ui.deleting ||
        ui.sweeping ||
        ui.bindingForum ||
        ui.bumpTarget ||
        ui.loginDialog ||
        ui.inspectTarget ||
        ui.externalUrlRequest ||
        ui.fullscreenElement,
    ) ||
    event.key !== 'Escape' ||
    isImeComposing(event)
  );
}
