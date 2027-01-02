import { api, type PatrolStatus } from '../api';
import { getBeijingDateKey, sanitizeSignForumsForDate } from '../utils/beijing-date';
import type {
  AuditEvent,
  BookmarkItem,
  CommentItem,
  Forum,
  HotTopicItem,
  MediaItem,
  MessageUnreadSummary,
  OfficialBookmarkItem,
  OfficialNoticesPage,
  PersonalizedFeedPage,
  PrivateMessageContact,
  ReadHistoryItem,
  ReviewQueueItem,
  RulePreset,
  SignForumListSnapshot,
  ThreadDetail,
  ThreadSummary,
  TiebaAgreePage,
  TiebaMessagePage,
  UserCard,
  UserSearchItem,
} from '../types';
import { loadPref } from '../utils/storage';

interface Entry<T> {
  value: T;
  at: number;
}

export interface CommentsPage {
  items: CommentItem[];
  has_more: boolean;
}

export interface ForumFeedSnapshot {
  threads: ThreadSummary[];
  page: number;
  hasMore: boolean;
}

export interface ThreadPreviewSeed {
  tid: number;
  fid?: number;
  fname?: string;
  forum_avatar?: string;
  title?: string;
  author_name?: string;
  author_avatar?: string;
  author_portrait?: string;
  author_level?: number;
  author_ip?: string;
  author_is_bawu?: boolean;
  author_user_id?: number;
  author_tieba_uid?: number;
  author_user_name?: string;
  reply_num?: number;
  view_num?: number;
  agree_num?: number;
  create_time?: number;
  excerpt?: string;
  is_good?: boolean;
  is_top?: boolean;
  images?: MediaItem[];
}

export interface ForumPreviewSeed {
  fid: number;
  fname: string;
  avatar_url?: string;
  level_id?: number;
  is_sign_in?: boolean;
  member_num?: number;
  post_num?: number;
  slogan?: string;
}

export interface PmContactsSnapshot {
  items: PrivateMessageContact[];
  hasMore: boolean;
  nextOffset: number;
  totalUnread: number;
}

export interface FanMessagesPage {
  items: UserSearchItem[];
  has_more: boolean;
  page?: number;
}

export type MessageSummarySnapshot = MessageUnreadSummary & { unread_bazhu?: number };

export interface BookmarksSnapshot {
  local: BookmarkItem[];
  official: OfficialBookmarkItem[];
  offset: number;
  more: boolean;
}

interface PersistedSnapshotV2 {
  version: 2;
  savedAt: number;
  personalizedFeed?: Entry<PersonalizedFeedPage>;
  signForums?: Entry<SignForumListSnapshot>;
  forums?: Entry<Forum[]>;
  meProfile?: Entry<UserCard>;
  hotTopics?: Entry<HotTopicItem[]>;
  bookmarks?: Entry<BookmarksSnapshot>;
  history?: Entry<ReadHistoryItem[]>;
  reviews?: Entry<ReviewQueueItem[]>;
  presets?: Entry<RulePreset[]>;
  patrolRaw?: Entry<PatrolStatus>;
  auditLogs?: Entry<AuditEvent[]>;
  forumFeeds?: Array<[string, Entry<ForumFeedSnapshot>]>;
  messages?: Array<[string, Entry<TiebaMessagePage>]>;
  agrees?: Array<[string, Entry<TiebaAgreePage>]>;
  fans?: Array<[string, Entry<FanMessagesPage>]>;
  notices?: Entry<OfficialNoticesPage>;
  messageSummary?: Entry<MessageSummarySnapshot>;
  pmContacts?: Array<[string, Entry<PmContactsSnapshot>]>;
  threads?: Array<[string, Entry<ThreadDetail>]>;
}

const LAST_SCOPE_KEY = 'tieba_prime_swr_last_scope';
const STORAGE_PREFIX = 'tieba_prime_swr_v2:';
const PERSIST_DEBOUNCE_MS = 200;

const MAX_FORUMS = 24;
const MAX_THREADS = 32;
const MAX_COMMENTS = 48;
const MAX_USERS = 48;
const MAX_PREVIEWS = 64;
const MAX_MEMOS = 64;
const TTL_MS = 10 * 60_000;
const COMMENTS_TTL_MS = 3 * 60_000;

// 持久化配额上限（仅保留高频轻量快照，避免撑爆 localStorage）
const PERSIST_FEED_ITEMS = 30;
const PERSIST_MAX_FORUMS = 6;
const PERSIST_FORUM_THREADS = 25;
const PERSIST_MSG_ITEMS = 20;
const PERSIST_FANS_ITEMS = 30;
const PERSIST_NOTICES_ITEMS = 40;
const PERSIST_PM_CONTACTS = 30;
const PERSIST_MAX_THREADS = 6;
const PERSIST_HOT_TOPICS = 30;
const PERSIST_BOOKMARKS_ITEMS = 30;
const PERSIST_HISTORY_ITEMS = 30;
const PERSIST_REVIEWS_ITEMS = 30;
const PERSIST_PRESETS_ITEMS = 50;
const PERSIST_PATROL_RUNS = 20;
const PERSIST_AUDIT_LOGS = 50;
const MESSAGES_PREWARM_TTL_MS = 2 * 60_000;

function canUseStorage(): boolean {
  try {
    return typeof localStorage !== 'undefined';
  } catch {
    return false;
  }
}

function safeStringify(value: unknown): string {
  return JSON.stringify(value, (_key, val) => (typeof val === 'bigint' ? Number(val) : val));
}

function trimMap<T>(map: Map<string, Entry<T>>, max: number): void {
  while (map.size > max) {
    const oldest = map.keys().next().value;
    if (oldest === undefined) break;
    map.delete(oldest);
  }
}

function trimPlainMap<K, V>(map: Map<K, V>, max: number): void {
  while (map.size > max) {
    const oldest = map.keys().next().value;
    if (oldest === undefined) break;
    map.delete(oldest);
  }
}

function isFreshEntry<T>(entry: Entry<T> | undefined, maxAgeMs = TTL_MS): boolean {
  return !!entry && Date.now() - entry.at <= maxAgeMs;
}

/**
 * 按当前账号隔离的持久化瞬开快照（先显旧页，后台静默刷新）。
 *
 * - 冷启动读取上次账号标识，在账号列表返回前即可 0ms 渲染上次页面；
 * - 所有 get*() 只要存在快照就会返回（即使超过 10 分钟或重启后），绝不因过期变空白骨架；
 * - 需要节流判断时请使用对应的 isFresh*() 方法；
 * - 跨页瞬时预览（threadPreviews / forumPreviews）仅存内存 LRU。
 */
class SwrCache {
  #scope = 'guest';
  #feeds = new Map<string, Entry<ForumFeedSnapshot>>();
  #threads = new Map<string, Entry<ThreadDetail>>();
  #comments = new Map<string, Entry<CommentsPage>>();
  #inflightComments = new Map<string, Promise<CommentsPage | null>>();
  #users = new Map<string, Entry<UserCard>>();
  #messages = new Map<string, Entry<TiebaMessagePage>>();
  #agrees = new Map<string, Entry<TiebaAgreePage>>();
  #fans = new Map<string, Entry<FanMessagesPage>>();
  #notices = new Map<string, Entry<OfficialNoticesPage>>();
  #messageSummary = new Map<string, Entry<MessageSummarySnapshot>>();
  #pmContacts = new Map<string, Entry<PmContactsSnapshot>>();
  #prewarmedAt = new Map<string, number>();
  #prewarmInflight = new Map<string, Promise<void>>();
  #prewarmEpoch = 0;
  #signForums = new Map<string, Entry<SignForumListSnapshot>>();
  #forums = new Map<string, Entry<Forum[]>>();
  /** 各页面自己的列表快照（名单、日志、发言记录等），只留在内存里 */
  #memos = new Map<string, Entry<unknown>>();
  #personalizedFeed = new Map<string, Entry<PersonalizedFeedPage>>();
  #meProfile = new Map<string, Entry<UserCard>>();
  #hotTopics = new Map<string, Entry<HotTopicItem[]>>();
  #bookmarks = new Map<string, Entry<BookmarksSnapshot>>();
  #history = new Map<string, Entry<ReadHistoryItem[]>>();
  #reviews = new Map<string, Entry<ReviewQueueItem[]>>();
  #presets = new Map<string, Entry<RulePreset[]>>();
  #patrolRaw = new Map<string, Entry<PatrolStatus>>();
  #auditLogs = new Map<string, Entry<AuditEvent[]>>();
  #threadPreviews = new Map<number, ThreadPreviewSeed>();
  #forumPreviews = new Map<number, ForumPreviewSeed>();
  #inFlight = new Set<string>();
  #activePrefetches = 0;
  #persistTimer: ReturnType<typeof setTimeout> | null = null;
  #dirtyScope: string | null = null;
  #scopeListeners = new Set<(scope: string) => void>();
  static readonly #MAX_PREFETCH = 2;

  onScopeChange(cb: (scope: string) => void): () => void {
    this.#scopeListeners.add(cb);
    return () => this.#scopeListeners.delete(cb);
  }

  constructor() {
    if (!canUseStorage()) return;
    try {
      const last = localStorage.getItem(LAST_SCOPE_KEY);
      if (last) {
        this.#scope = last;
        this.#hydrate(last);
      }
    } catch {
      // 忽略受限存储环境
    }
  }

  get scope(): string {
    return this.#scope;
  }

  setScope(accountKey: string): void {
    const next = accountKey || 'guest';
    if (next === this.#scope) return;
    this.#flushPersist();
    this.#scope = next;
    this.#clearMemory();
    this.#threadPreviews.clear();
    this.#forumPreviews.clear();
    if (canUseStorage()) {
      try {
        localStorage.setItem(LAST_SCOPE_KEY, next);
      } catch {
        // 忽略受限存储环境
      }
      this.#hydrate(next);
    }
    for (const cb of this.#scopeListeners) {
      try {
        cb(next);
      } catch {
        // 忽略单个监听者异常
      }
    }
  }

  #clearMemory(): void {
    this.#feeds.clear();
    this.#threads.clear();
    this.#comments.clear();
    this.#inflightComments.clear();
    this.#users.clear();
    this.#messages.clear();
    this.#agrees.clear();
    this.#fans.clear();
    this.#notices.clear();
    this.#messageSummary.clear();
    this.#pmContacts.clear();
    this.#prewarmedAt.clear();
    this.#prewarmInflight.clear();
    this.#prewarmEpoch += 1;
    this.#signForums.clear();
    this.#forums.clear();
    this.#memos.clear();
    this.#personalizedFeed.clear();
    this.#meProfile.clear();
    this.#hotTopics.clear();
    this.#bookmarks.clear();
    this.#history.clear();
    this.#reviews.clear();
    this.#presets.clear();
    this.#patrolRaw.clear();
    this.#auditLogs.clear();
    this.#inFlight.clear();
  }

  clear(wipeStorage = false): void {
    if (this.#persistTimer) {
      clearTimeout(this.#persistTimer);
      this.#persistTimer = null;
    }
    this.#dirtyScope = null;
    const oldScope = this.#scope;
    this.#clearMemory();
    this.#threadPreviews.clear();
    this.#forumPreviews.clear();
    if (wipeStorage && canUseStorage()) {
      try {
        localStorage.removeItem(`${STORAGE_PREFIX}${oldScope}`);
      } catch {
        // 忽略受限存储环境
      }
    }
  }

  #schedulePersist(): void {
    if (!canUseStorage() || this.#scope === 'guest') return;
    this.#dirtyScope = this.#scope;
    if (this.#persistTimer) clearTimeout(this.#persistTimer);
    this.#persistTimer = setTimeout(() => {
      this.#persistTimer = null;
      this.#flushPersist();
    }, PERSIST_DEBOUNCE_MS);
  }

  #buildPersistedSnapshot(scope: string, compact = false): PersistedSnapshotV2 {
    const snap: PersistedSnapshotV2 = { version: 2, savedAt: Date.now() };

    const pf = this.#personalizedFeed.get(scope);
    if (pf) {
      snap.personalizedFeed = {
        at: pf.at,
        value: {
          ...pf.value,
          items: pf.value.items.slice(0, compact ? 15 : PERSIST_FEED_ITEMS),
        },
      };
    }

    const sf = this.#signForums.get(scope);
    if (sf) {
      snap.signForums = sf;
    }

    const forums = this.#forums.get(scope);
    if (forums) snap.forums = forums;

    const me = this.#meProfile.get(scope);
    if (me) {
      snap.meProfile = me;
    }

    const hotTopics = this.#hotTopics.get(scope);
    if (hotTopics) {
      snap.hotTopics = {
        at: hotTopics.at,
        value: hotTopics.value.slice(0, compact ? 15 : PERSIST_HOT_TOPICS),
      };
    }

    const bookmarks = this.#bookmarks.get(scope);
    if (bookmarks) {
      const cap = compact ? 15 : PERSIST_BOOKMARKS_ITEMS;
      const official = bookmarks.value.official.slice(0, cap);
      const truncatedOfficial = bookmarks.value.official.length > official.length;
      snap.bookmarks = {
        at: bookmarks.at,
        value: {
          local: bookmarks.value.local.slice(0, cap),
          official,
          offset: truncatedOfficial ? official.length : bookmarks.value.offset,
          more: bookmarks.value.more || truncatedOfficial,
        },
      };
    }

    const history = this.#history.get(scope);
    if (history) {
      snap.history = {
        at: history.at,
        value: history.value.slice(0, compact ? 15 : PERSIST_HISTORY_ITEMS),
      };
    }

    const reviews = this.#reviews.get(scope);
    if (reviews) {
      snap.reviews = {
        at: reviews.at,
        value: reviews.value.slice(0, compact ? 15 : PERSIST_REVIEWS_ITEMS),
      };
    }

    const presets = this.#presets.get(scope);
    if (presets) {
      snap.presets = {
        at: presets.at,
        value: presets.value.slice(0, compact ? 25 : PERSIST_PRESETS_ITEMS),
      };
    }

    const patrolRaw = this.#patrolRaw.get(scope);
    if (patrolRaw) {
      const maxRuns = compact ? 10 : PERSIST_PATROL_RUNS;
      snap.patrolRaw = {
        at: patrolRaw.at,
        value: {
          ...patrolRaw.value,
          recent_runs: Array.isArray(patrolRaw.value.recent_runs)
            ? patrolRaw.value.recent_runs.slice(0, maxRuns)
            : [],
        },
      };
    }

    const auditLogs = this.#auditLogs.get(scope);
    if (auditLogs) {
      snap.auditLogs = {
        at: auditLogs.at,
        value: auditLogs.value.slice(0, compact ? 20 : PERSIST_AUDIT_LOGS),
      };
    }

    const feedEntries: Array<[string, Entry<ForumFeedSnapshot>]> = [];
    const feedPrefix = `${scope}:`;
    for (const [key, entry] of this.#feeds) {
      if (!key.startsWith(feedPrefix)) continue;
      feedEntries.push([
        key,
        {
          at: entry.at,
          value: {
            ...entry.value,
            page: 1,
            threads: entry.value.threads.slice(0, compact ? 12 : PERSIST_FORUM_THREADS),
          },
        },
      ]);
    }
    const maxForums = compact ? 3 : PERSIST_MAX_FORUMS;
    if (feedEntries.length > 0) snap.forumFeeds = feedEntries.slice(-maxForums);

    const msgEntries: Array<[string, Entry<TiebaMessagePage>]> = [];
    for (const [key, entry] of this.#messages) {
      if (!key.startsWith(feedPrefix)) continue;
      msgEntries.push([
        key,
        {
          at: entry.at,
          value: {
            ...entry.value,
            page: 1,
            items: entry.value.items.slice(0, compact ? 10 : PERSIST_MSG_ITEMS),
          },
        },
      ]);
    }
    if (msgEntries.length > 0) snap.messages = msgEntries.slice(-6);

    const agreeEntries: Array<[string, Entry<TiebaAgreePage>]> = [];
    for (const [key, entry] of this.#agrees) {
      if (!key.startsWith(feedPrefix)) continue;
      agreeEntries.push([
        key,
        {
          at: entry.at,
          value: {
            ...entry.value,
            page: 1,
            items: entry.value.items.slice(0, compact ? 10 : PERSIST_MSG_ITEMS),
          },
        },
      ]);
    }
    if (agreeEntries.length > 0) snap.agrees = agreeEntries.slice(-4);

    const fanEntries: Array<[string, Entry<FanMessagesPage>]> = [];
    for (const [key, entry] of this.#fans) {
      if (!key.startsWith(feedPrefix)) continue;
      fanEntries.push([
        key,
        {
          at: entry.at,
          value: {
            ...entry.value,
            page: 1,
            items: entry.value.items.slice(0, compact ? 15 : PERSIST_FANS_ITEMS),
          },
        },
      ]);
    }
    if (fanEntries.length > 0) snap.fans = fanEntries.slice(-4);

    const notices = this.#notices.get(scope);
    if (notices) {
      snap.notices = {
        at: notices.at,
        value: {
          ...notices.value,
          items: notices.value.items.slice(0, compact ? 20 : PERSIST_NOTICES_ITEMS),
        },
      };
    }

    const summary = this.#messageSummary.get(scope);
    if (summary) {
      snap.messageSummary = summary;
    }

    const pmEntries: Array<[string, Entry<PmContactsSnapshot>]> = [];
    for (const [key, entry] of this.#pmContacts) {
      if (!key.startsWith(feedPrefix)) continue;
      pmEntries.push([
        key,
        {
          at: entry.at,
          value: {
            ...entry.value,
            items: entry.value.items.slice(0, compact ? 15 : PERSIST_PM_CONTACTS),
          },
        },
      ]);
    }
    if (pmEntries.length > 0) snap.pmContacts = pmEntries.slice(-4);

    const threadEntries: Array<[string, Entry<ThreadDetail>]> = [];
    for (const [key, entry] of this.#threads) {
      if (!key.startsWith(feedPrefix)) continue;
      // 仅持久化常规第 1 页（:1:0）
      if (!key.endsWith(':1:0')) continue;
      threadEntries.push([key, entry]);
    }
    const maxThreads = compact ? 2 : PERSIST_MAX_THREADS;
    if (threadEntries.length > 0) snap.threads = threadEntries.slice(-maxThreads);

    return snap;
  }

  #flushPersist(): void {
    if (!canUseStorage()) return;
    const scope = this.#dirtyScope;
    this.#dirtyScope = null;
    if (!scope || scope === 'guest') return;
    const storageKey = `${STORAGE_PREFIX}${scope}`;
    try {
      const payload = safeStringify(this.#buildPersistedSnapshot(scope, false));
      localStorage.setItem(storageKey, payload);
    } catch {
      // 容量超限时降量重试一次；仍失败则静默跳过
      try {
        const compactPayload = safeStringify(this.#buildPersistedSnapshot(scope, true));
        localStorage.setItem(storageKey, compactPayload);
      } catch {
        // 忽略受限存储环境
      }
    }
  }

  #hydrate(scope: string): void {
    if (!canUseStorage() || !scope || scope === 'guest') return;
    try {
      const raw = localStorage.getItem(`${STORAGE_PREFIX}${scope}`);
      if (!raw) return;
      const parsed = JSON.parse(raw) as PersistedSnapshotV2 | null;
      if (!parsed || parsed.version !== 2) return;

      if (parsed.personalizedFeed?.value) {
        this.#personalizedFeed.set(scope, parsed.personalizedFeed);
      }
      if (parsed.signForums?.value) {
        const { snapshot } = sanitizeSignForumsForDate(
          parsed.signForums.value,
          parsed.signForums.at,
        );
        // 保留原始写入时间 at：若已跨北京自然日，isFreshSignForums() 会立即返回 false 强制拉新，
        // 同时 snapshot 的昨日已签状态已被归零，彻底避免瞬开误显示昨日“已签”。
        this.#signForums.set(scope, { value: snapshot, at: parsed.signForums.at });
      }
      if (Array.isArray(parsed.forums?.value)) {
        this.#forums.set(scope, parsed.forums);
      }
      if (parsed.meProfile?.value) {
        this.#meProfile.set(scope, parsed.meProfile);
      }
      if (Array.isArray(parsed.hotTopics?.value)) {
        this.#hotTopics.set(scope, parsed.hotTopics);
      }
      if (
        parsed.bookmarks?.value &&
        Array.isArray(parsed.bookmarks.value.local) &&
        Array.isArray(parsed.bookmarks.value.official)
      ) {
        this.#bookmarks.set(scope, parsed.bookmarks);
      }
      if (Array.isArray(parsed.history?.value)) {
        this.#history.set(scope, parsed.history);
      }
      if (Array.isArray(parsed.reviews?.value)) {
        this.#reviews.set(scope, parsed.reviews);
      }
      if (Array.isArray(parsed.presets?.value)) {
        this.#presets.set(scope, parsed.presets);
      }
      if (parsed.patrolRaw?.value && typeof parsed.patrolRaw.value === 'object') {
        this.#patrolRaw.set(scope, parsed.patrolRaw);
      }
      if (Array.isArray(parsed.auditLogs?.value)) {
        this.#auditLogs.set(scope, parsed.auditLogs);
      }
      if (Array.isArray(parsed.forumFeeds)) {
        for (const entry of parsed.forumFeeds) {
          try {
            if (Array.isArray(entry) && typeof entry[0] === 'string' && entry[1]?.value) {
              this.#feeds.set(entry[0], entry[1]);
            }
          } catch {
            // 单条损坏跳过，不中止后续水合
          }
        }
      }
      if (Array.isArray(parsed.messages)) {
        for (const entry of parsed.messages) {
          try {
            if (Array.isArray(entry) && typeof entry[0] === 'string' && entry[1]?.value) {
              this.#messages.set(entry[0], entry[1]);
            }
          } catch {
            // 单条损坏跳过，不中止后续水合
          }
        }
      }
      if (Array.isArray(parsed.agrees)) {
        for (const entry of parsed.agrees) {
          try {
            if (Array.isArray(entry) && typeof entry[0] === 'string' && entry[1]?.value) {
              this.#agrees.set(entry[0], entry[1]);
            }
          } catch {
            // 单条损坏跳过，不中止后续水合
          }
        }
      }
      if (Array.isArray(parsed.fans)) {
        for (const entry of parsed.fans) {
          try {
            if (Array.isArray(entry) && typeof entry[0] === 'string' && Array.isArray(entry[1]?.value?.items)) {
              this.#fans.set(entry[0], entry[1]);
            }
          } catch {
            // 单条损坏跳过，不中止后续水合
          }
        }
      }
      if (parsed.notices?.value && Array.isArray(parsed.notices.value.items)) {
        this.#notices.set(scope, parsed.notices);
      }
      if (parsed.messageSummary?.value && typeof parsed.messageSummary.value === 'object') {
        this.#messageSummary.set(scope, parsed.messageSummary);
      }
      if (Array.isArray(parsed.pmContacts)) {
        for (const entry of parsed.pmContacts) {
          try {
            if (Array.isArray(entry) && typeof entry[0] === 'string' && entry[1]?.value) {
              this.#pmContacts.set(entry[0], entry[1]);
            }
          } catch {
            // 单条损坏跳过，不中止后续水合
          }
        }
      }
      if (Array.isArray(parsed.threads)) {
        for (const entry of parsed.threads) {
          try {
            if (Array.isArray(entry) && typeof entry[0] === 'string' && entry[1]?.value) {
              this.#threads.set(entry[0], entry[1]);
            }
          } catch {
            // 单条损坏跳过，不中止后续水合
          }
        }
      }
    } catch {
      // 损坏的本地快照直接忽略
    }
  }

  /** 跨页瞬时预览：点击帖子前写入（纯内存 LRU） */
  seedThreadPreview(seed: ThreadPreviewSeed): void {
    if (!seed.tid) return;
    const prev = this.#threadPreviews.get(seed.tid);
    const patch = Object.fromEntries(
      Object.entries(seed).filter(([, value]) => value !== undefined),
    ) as Partial<ThreadPreviewSeed>;
    const merged: ThreadPreviewSeed = { ...(prev ?? { tid: seed.tid }), ...patch };
    this.#threadPreviews.delete(seed.tid);
    this.#threadPreviews.set(seed.tid, merged);
    trimPlainMap(this.#threadPreviews, MAX_PREVIEWS);
  }

  getThreadPreview(tid: number): ThreadPreviewSeed | null {
    return this.#threadPreviews.get(tid) ?? null;
  }

  /** 跨页瞬时预览：点击贴吧前写入（纯内存 LRU） */
  seedForumPreview(seed: ForumPreviewSeed): void {
    if (!seed.fid) return;
    const prev = this.#forumPreviews.get(seed.fid);
    const merged: ForumPreviewSeed = { ...prev, ...seed };
    this.#forumPreviews.delete(seed.fid);
    this.#forumPreviews.set(seed.fid, merged);
    trimPlainMap(this.#forumPreviews, MAX_PREVIEWS);
  }

  getForumPreview(fid: number): ForumPreviewSeed | null {
    return this.#forumPreviews.get(fid) ?? null;
  }

  /** 悬停预取帖子首屏（去重、并发上限 2、静默失败） */
  prefetchThread(tid: number, fid?: number): void {
    if (!tid || this.isFreshThread(tid, 1, false)) return;
    const scope = this.#scope;
    const key = `t:${scope}:${tid}`;
    if (this.#inFlight.has(key) || this.#activePrefetches >= SwrCache.#MAX_PREFETCH) return;
    this.#inFlight.add(key);
    this.#activePrefetches++;
    api
      .thread(tid, { page: 1, fid, lzOnly: false })
      .then((res) => {
        if (this.#scope === scope && res) this.setThread(tid, 1, false, res);
      })
      .catch(() => {})
      .finally(() => {
        this.#inFlight.delete(key);
        this.#activePrefetches = Math.max(0, this.#activePrefetches - 1);
      });
  }

  /** 悬停预取贴吧首屏（去重、并发上限 2、静默失败） */
  prefetchForum(fid: number, requested?: number, fname?: string): void {
    // 不指定时按用户上次选的排序取，和进吧后真正要显示的一致
    const preferred = requested ?? loadPref('feed.sort', 0);
    const sort = [0, 1, 2].includes(preferred) ? preferred : 0;
    const cleanFname = fname?.trim() || undefined;
    if ((!fid && !cleanFname) || (fid > 0 && this.isFreshFeed(fid, sort, false))) return;
    const scope = this.#scope;
    const key = `f:${scope}:${fid}:${cleanFname ?? ''}:${sort}`;
    if (this.#inFlight.has(key) || this.#activePrefetches >= SwrCache.#MAX_PREFETCH) return;
    this.#inFlight.add(key);
    this.#activePrefetches++;
    api
      .threads(fid, 1, sort, undefined, cleanFname ? { fname: cleanFname } : undefined)
      .then((res) => {
        if (this.#scope === scope && res && fid > 0) {
          this.setFeed(fid, sort, false, {
            threads: res.items,
            page: 1,
            hasMore: res.has_more,
          });
        }
      })
      .catch(() => {})
      .finally(() => {
        this.#inFlight.delete(key);
        this.#activePrefetches = Math.max(0, this.#activePrefetches - 1);
      });
  }

  #feedKey(fid: number, sort: number, goodOnly: boolean): string {
    return `${this.#scope}:${fid}:${sort}:${goodOnly ? 1 : 0}`;
  }

  getFeed(fid: number, sort: number, goodOnly: boolean): ForumFeedSnapshot | null {
    const entry = this.#feeds.get(this.#feedKey(fid, sort, goodOnly));
    return entry ? entry.value : null;
  }

  isFreshFeed(fid: number, sort: number, goodOnly: boolean): boolean {
    return isFreshEntry(this.#feeds.get(this.#feedKey(fid, sort, goodOnly)));
  }

  setFeed(fid: number, sort: number, goodOnly: boolean, value: ForumFeedSnapshot, expectedScope?: string): void {
    if (expectedScope !== undefined && expectedScope !== this.#scope) return;
    const key = this.#feedKey(fid, sort, goodOnly);
    this.#feeds.delete(key);
    this.#feeds.set(key, { value, at: Date.now() });
    trimMap(this.#feeds, MAX_FORUMS);
    this.#schedulePersist();
  }

  invalidateForum(fid: number): void {
    const prefix = `${this.#scope}:${fid}:`;
    let changed = false;
    for (const key of this.#feeds.keys()) {
      if (key.startsWith(prefix)) {
        this.#feeds.delete(key);
        changed = true;
      }
    }
    if (changed) this.#schedulePersist();
  }

  patchThreadSummary(fid: number, tid: number, patch: Partial<Pick<ThreadSummary, 'is_good' | 'is_top' | 'display_mode'>>): void {
    const prefix = `${this.#scope}:${fid}:`;
    let changed = false;
    for (const [key, entry] of this.#feeds) {
      if (!key.startsWith(prefix)) continue;
      entry.value = {
        ...entry.value,
        threads: entry.value.threads.map((t) => (t.tid === tid ? { ...t, ...patch } : t)),
      };
      changed = true;
    }
    for (const [key, entry] of this.#threads) {
      if (key.startsWith(`${this.#scope}:${tid}:`)) {
        entry.value = {
          ...entry.value,
          thread: { ...entry.value.thread, ...patch },
        };
        changed = true;
      }
    }
    if (changed) this.#schedulePersist();
  }

  removeThread(tid: number): void {
    let changed = false;
    for (const [, entry] of this.#feeds) {
      const next = entry.value.threads.filter((t) => t.tid !== tid);
      if (next.length !== entry.value.threads.length) {
        entry.value = { ...entry.value, threads: next };
        changed = true;
      }
    }
    for (const key of this.#threads.keys()) {
      if (key.startsWith(`${this.#scope}:${tid}:`)) {
        this.#threads.delete(key);
        changed = true;
      }
    }
    this.#threadPreviews.delete(tid);
    if (changed) this.#schedulePersist();
  }

  getThread(tid: number, page: number, lzOnly: boolean): ThreadDetail | null {
    const key = `${this.#scope}:${tid}:${page}:${lzOnly ? 1 : 0}`;
    const entry = this.#threads.get(key);
    return entry ? entry.value : null;
  }

  isFreshThread(tid: number, page: number, lzOnly: boolean): boolean {
    const key = `${this.#scope}:${tid}:${page}:${lzOnly ? 1 : 0}`;
    return isFreshEntry(this.#threads.get(key));
  }

  setThread(tid: number, page: number, lzOnly: boolean, value: ThreadDetail, expectedScope?: string): void {
    if (expectedScope !== undefined && expectedScope !== this.#scope) return;
    const key = `${this.#scope}:${tid}:${page}:${lzOnly ? 1 : 0}`;
    this.#threads.delete(key);
    this.#threads.set(key, { value, at: Date.now() });
    trimMap(this.#threads, MAX_THREADS);
    if (page === 1 && !lzOnly) this.#schedulePersist();
  }

  invalidateThread(tid: number): void {
    const prefix = `${this.#scope}:${tid}:`;
    let changed = false;
    for (const key of this.#threads.keys()) {
      if (key.startsWith(prefix)) {
        this.#threads.delete(key);
        changed = true;
      }
    }
    if (changed) this.#schedulePersist();
  }

  #commentsKey(tid: number, pid: number): string {
    return `${this.#scope}:${tid}:${pid}`;
  }

  /** 读取楼中楼第 1 页内存缓存（TTL 3 分钟，切换账号自动清空） */
  getComments(tid: number, pid: number): CommentsPage | null {
    if (!tid || !pid) return null;
    const key = this.#commentsKey(tid, pid);
    const entry = this.#comments.get(key);
    if (!entry) return null;
    if (Date.now() - entry.at > COMMENTS_TTL_MS) {
      this.#comments.delete(key);
      return null;
    }
    return entry.value;
  }

  /** 写入楼中楼第 1 页内存缓存（最多保留 48 个楼层） */
  setComments(tid: number, pid: number, page: CommentsPage, expectedScope?: string): void {
    if (!tid || !pid) return;
    if (expectedScope !== undefined && expectedScope !== this.#scope) return;
    const key = this.#commentsKey(tid, pid);
    this.#comments.delete(key);
    this.#comments.set(key, { value: page, at: Date.now() });
    trimMap(this.#comments, MAX_COMMENTS);
  }

  /** 失效指定楼层的楼中楼缓存与在途请求标记 */
  invalidateComments(tid: number, pid: number): void {
    if (!tid || !pid) return;
    const key = this.#commentsKey(tid, pid);
    this.#comments.delete(key);
    this.#inflightComments.delete(key);
  }

  /** 预加载楼中楼第 1 页：命中新鲜缓存直接返回，在途请求自动去重复用同一个 Promise */
  prefetchComments(tid: number, pid: number, _accountId?: string): Promise<CommentsPage | null> {
    if (!tid || !pid) return Promise.resolve(null);
    const cached = this.getComments(tid, pid);
    if (cached) return Promise.resolve(cached);
    const scope = this.#scope;
    const key = this.#commentsKey(tid, pid);
    const existing = this.#inflightComments.get(key);
    if (existing) return existing;
    const req: Promise<CommentsPage | null> = api
      .comments(tid, pid, 1)
      .then((res) => {
        if (this.#scope === scope && this.#inflightComments.get(key) === req && res) {
          this.setComments(tid, pid, res);
        }
        return res;
      })
      .catch(() => null)
      .finally(() => {
        if (this.#inflightComments.get(key) === req) {
          this.#inflightComments.delete(key);
        }
      });
    this.#inflightComments.set(key, req);
    return req;
  }

  #userKey(query: string): string {
    const trimmed = query.trim();
    const normalized = /^tb\.1\./i.test(trimmed) ? trimmed.split('?')[0].trim() : trimmed;
    return `${this.#scope}:${normalized}`;
  }

  getUser(query: string): UserCard | null {
    const entry = this.#users.get(this.#userKey(query));
    return entry ? entry.value : null;
  }

  isFreshUser(query: string): boolean {
    return isFreshEntry(this.#users.get(this.#userKey(query)));
  }

  setUser(query: string, value: UserCard, expectedScope?: string): void {
    if (expectedScope !== undefined && expectedScope !== this.#scope) return;
    const now = Date.now();
    const keys = new Set<string>([this.#userKey(query)]);
    if (value.portrait?.trim()) keys.add(this.#userKey(value.portrait));
    if (value.user_name?.trim()) keys.add(this.#userKey(value.user_name));
    for (const key of keys) {
      this.#users.delete(key);
      this.#users.set(key, { value, at: now });
    }
    trimMap(this.#users, MAX_USERS);
  }

  invalidateUser(portraitOrQuery: string): void {
    const targetKey = this.#userKey(portraitOrQuery);
    const plainTarget = portraitOrQuery.split('?')[0].trim();
    for (const [key, entry] of this.#users) {
      const entryPlain = entry.value.portrait?.split('?')[0].trim() ?? '';
      if (key === targetKey || (plainTarget && entryPlain === plainTarget)) {
        this.#users.delete(key);
      }
    }
  }

  getMessages(accountId: string, tab: 'replies' | 'mentions'): TiebaMessagePage | null {
    const key = `${this.#scope}:${accountId}:${tab}`;
    const entry = this.#messages.get(key);
    return entry ? entry.value : null;
  }

  isFreshMessages(accountId: string, tab: 'replies' | 'mentions'): boolean {
    const key = `${this.#scope}:${accountId}:${tab}`;
    return isFreshEntry(this.#messages.get(key));
  }

  setMessages(accountId: string, tab: 'replies' | 'mentions', value: TiebaMessagePage, expectedScope?: string): void {
    if (expectedScope !== undefined && expectedScope !== this.#scope) return;
    const key = `${this.#scope}:${accountId}:${tab}`;
    this.#messages.delete(key);
    this.#messages.set(key, { value, at: Date.now() });
    trimMap(this.#messages, 16);
    this.#schedulePersist();
  }

  getAgreeMessages(accountId: string): TiebaAgreePage | null {
    const key = `${this.#scope}:${accountId}:notices`;
    const entry = this.#agrees.get(key);
    return entry ? entry.value : null;
  }

  isFreshAgreeMessages(accountId: string): boolean {
    const key = `${this.#scope}:${accountId}:notices`;
    return isFreshEntry(this.#agrees.get(key));
  }

  setAgreeMessages(accountId: string, value: TiebaAgreePage, expectedScope?: string): void {
    if (expectedScope !== undefined && expectedScope !== this.#scope) return;
    const key = `${this.#scope}:${accountId}:notices`;
    this.#agrees.delete(key);
    this.#agrees.set(key, { value, at: Date.now() });
    trimMap(this.#agrees, 8);
    this.#schedulePersist();
  }

  getFans(accountId: string): FanMessagesPage | null {
    const key = `${this.#scope}:${accountId}:fans`;
    const entry = this.#fans.get(key);
    return entry ? entry.value : null;
  }

  isFreshFans(accountId: string): boolean {
    const key = `${this.#scope}:${accountId}:fans`;
    return isFreshEntry(this.#fans.get(key));
  }

  setFans(accountId: string, value: FanMessagesPage, expectedScope?: string): void {
    if (expectedScope !== undefined && expectedScope !== this.#scope) return;
    const key = `${this.#scope}:${accountId}:fans`;
    this.#fans.delete(key);
    this.#fans.set(key, {
      value: {
        items: value.items,
        has_more: Boolean(value.has_more),
        page: value.page ?? 1,
      },
      at: Date.now(),
    });
    trimMap(this.#fans, 8);
    this.#schedulePersist();
  }

  getNotices(): OfficialNoticesPage | null {
    const entry = this.#notices.get(this.#scope);
    return entry ? entry.value : null;
  }

  isFreshNotices(): boolean {
    return isFreshEntry(this.#notices.get(this.#scope));
  }

  setNotices(value: OfficialNoticesPage, expectedScope?: string): void {
    if (expectedScope !== undefined && expectedScope !== this.#scope) return;
    this.#notices.set(this.#scope, { value, at: Date.now() });
    this.#schedulePersist();
  }

  getMessageSummary(): MessageSummarySnapshot | null {
    const entry = this.#messageSummary.get(this.#scope);
    return entry ? entry.value : null;
  }

  isFreshMessageSummary(): boolean {
    return isFreshEntry(this.#messageSummary.get(this.#scope));
  }

  setMessageSummary(value: MessageSummarySnapshot, expectedScope?: string): void {
    if (expectedScope !== undefined && expectedScope !== this.#scope) return;
    this.#messageSummary.set(this.#scope, { value, at: Date.now() });
    this.#schedulePersist();
  }

  /**
   * 登录后空闲后台预热消息中心首屏缓存（带作用域校验、TTL 去重与静默容错）。
   * 分两小波拉取，避免瞬时并发打爆弱网或移动端连接池。
   */
  prewarmMessages(
    accountId: string,
    opts?: { force?: boolean; loadSummary?: () => Promise<void> },
  ): Promise<void> {
    if (!accountId || accountId === 'guest' || this.#scope !== accountId) {
      return Promise.resolve();
    }
    const existing = this.#prewarmInflight.get(accountId);
    if (existing) return existing;
    const lastAt = this.#prewarmedAt.get(accountId) ?? 0;
    if (!opts?.force && lastAt > 0 && Date.now() - lastAt < MESSAGES_PREWARM_TTL_MS) {
      return Promise.resolve();
    }

    const epoch = this.#prewarmEpoch;
    const stale = () => epoch !== this.#prewarmEpoch || this.#scope !== accountId;
    this.#prewarmedAt.set(accountId, Date.now());

    const task = (async () => {
      const wave1: Array<Promise<unknown>> = [];
      if (opts?.force || !this.isFreshMessageSummary()) {
        if (opts?.loadSummary) {
          wave1.push(Promise.resolve().then(() => opts.loadSummary!()).catch(() => {}));
        } else {
          wave1.push(
            api
              .messageSummary({ accountId })
              .then((res) => {
                if (!stale()) this.setMessageSummary(res, accountId);
              })
              .catch(() => {}),
          );
        }
      }
      if (opts?.force || !this.isFreshNotices()) {
        wave1.push(
          api
            .officialNotices(accountId)
            .then((res) => {
              if (!stale()) this.setNotices(res, accountId);
            })
            .catch(() => {}),
        );
      }
      if (opts?.force || !this.isFreshPmContacts(accountId)) {
        wave1.push(
          api
            .privateContacts({ account_id: accountId, offset: 0 })
            .then((res) => {
              if (!stale()) {
                this.setPmContacts(
                  accountId,
                  {
                    items: res.contacts,
                    hasMore: res.has_more,
                    nextOffset: res.next_offset,
                    totalUnread: res.total_unread,
                  },
                  accountId,
                );
              }
            })
            .catch(() => {}),
        );
      }
      if (wave1.length > 0) await Promise.allSettled(wave1);
      if (stale()) return;

      const wave2: Array<Promise<unknown>> = [];
      if (opts?.force || !this.isFreshMessages(accountId, 'replies')) {
        wave2.push(
          api
            .messageReplies({ accountId, page: 1 })
            .then((res) => {
              if (!stale()) this.setMessages(accountId, 'replies', res, accountId);
            })
            .catch(() => {}),
        );
      }
      if (opts?.force || !this.isFreshMessages(accountId, 'mentions')) {
        wave2.push(
          api
            .messageMentions({ accountId, page: 1 })
            .then((res) => {
              if (!stale()) this.setMessages(accountId, 'mentions', res, accountId);
            })
            .catch(() => {}),
        );
      }
      if (opts?.force || !this.isFreshAgreeMessages(accountId)) {
        wave2.push(
          api
            .getAgreeMessages(1)
            .then((res) => {
              if (!stale()) this.setAgreeMessages(accountId, res, accountId);
            })
            .catch(() => {}),
        );
      }
      if (opts?.force || !this.isFreshFans(accountId)) {
        wave2.push(
          api
            .fanMessages({ page: 1, accountId })
            .then((res) => {
              if (!stale()) this.setFans(accountId, { ...res, page: 1 }, accountId);
            })
            .catch(() => {}),
        );
      }
      if (wave2.length > 0) await Promise.allSettled(wave2);
    })().finally(() => {
      if (this.#prewarmInflight.get(accountId) === task) {
        this.#prewarmInflight.delete(accountId);
      }
    });

    this.#prewarmInflight.set(accountId, task);
    return task;
  }

  getPmContacts(accountId: string): PmContactsSnapshot | null {
    const key = `${this.#scope}:${accountId}`;
    const entry = this.#pmContacts.get(key);
    return entry ? entry.value : null;
  }

  isFreshPmContacts(accountId: string): boolean {
    const key = `${this.#scope}:${accountId}`;
    return isFreshEntry(this.#pmContacts.get(key));
  }

  setPmContacts(accountId: string, value: PmContactsSnapshot, expectedScope?: string): void {
    if (expectedScope !== undefined && expectedScope !== this.#scope) return;
    const key = `${this.#scope}:${accountId}`;
    this.#pmContacts.delete(key);
    this.#pmContacts.set(key, { value, at: Date.now() });
    trimMap(this.#pmContacts, 8);
    this.#schedulePersist();
  }

  getSignForums(nowMs: number = Date.now()): SignForumListSnapshot | null {
    const entry = this.#signForums.get(this.#scope);
    if (!entry) return null;
    return sanitizeSignForumsForDate(entry.value, entry.at, nowMs).snapshot;
  }

  getSignForumsDateCst(): string | null {
    const entry = this.#signForums.get(this.#scope);
    if (!entry) return null;
    return getBeijingDateKey(entry.at);
  }

  isFreshSignForums(maxAgeMs = TTL_MS, nowMs: number = Date.now()): boolean {
    const entry = this.#signForums.get(this.#scope);
    if (!entry) return false;
    // 贴吧签到按北京时间 00:00 重置：跨日后无论距上次缓存多近，都必须视为过期并重新拉取。
    if (getBeijingDateKey(entry.at) !== getBeijingDateKey(nowMs)) return false;
    return nowMs - entry.at < maxAgeMs;
  }

  setSignForums(value: SignForumListSnapshot, expectedScope?: string): void {
    if (expectedScope !== undefined && expectedScope !== this.#scope) return;
    this.#signForums.set(this.#scope, { value, at: Date.now() });
    this.#schedulePersist();
  }

  patchSignForum(fid: number, isSignIn: boolean, nowMs: number = Date.now()): void {
    const entry = this.#signForums.get(this.#scope);
    if (entry) {
      const { snapshot: base, crossedDay } = sanitizeSignForumsForDate(
        entry.value,
        entry.at,
        nowMs,
      );
      const nextForums = base.forums.map((f) =>
        Number(f.fid) === fid ? { ...f, is_sign_in: isSignIn } : f,
      );
      this.#signForums.set(this.#scope, {
        value: { ...base, forums: nextForums },
        at: crossedDay ? nowMs : entry.at,
      });
      this.#schedulePersist();
    }
    const preview = this.#forumPreviews.get(fid);
    if (preview) {
      this.#forumPreviews.set(fid, { ...preview, is_sign_in: isSignIn });
    }
  }

  /** 关注与管辖的贴吧列表，冷启动时先摆出上次的 */
  getForums(): Forum[] | null {
    return this.#forums.get(this.#scope)?.value ?? null;
  }

  setForums(value: Forum[], expectedScope?: string): void {
    if (expectedScope !== undefined && expectedScope !== this.#scope) return;
    this.#forums.set(this.#scope, { value, at: Date.now() });
    this.#schedulePersist();
  }

  /** 读取页面自存的快照；过期也返回，是否还新鲜由 isFreshMemo 判断 */
  peek<T>(key: string): T | null {
    return (this.#memos.get(`${this.#scope}:${key}`)?.value as T | undefined) ?? null;
  }

  isFreshMemo(key: string): boolean {
    return isFreshEntry(this.#memos.get(`${this.#scope}:${key}`));
  }

  stash(key: string, value: unknown, expectedScope?: string): void {
    if (expectedScope !== undefined && expectedScope !== this.#scope) return;
    const full = `${this.#scope}:${key}`;
    this.#memos.delete(full);
    this.#memos.set(full, { value, at: Date.now() });
    trimMap(this.#memos, MAX_MEMOS);
  }

  forget(key: string): void {
    this.#memos.delete(`${this.#scope}:${key}`);
  }

  getPersonalizedFeed(): PersonalizedFeedPage | null {
    const entry = this.#personalizedFeed.get(this.#scope);
    return entry ? entry.value : null;
  }

  isFreshPersonalizedFeed(maxAgeMs = TTL_MS): boolean {
    return isFreshEntry(this.#personalizedFeed.get(this.#scope), maxAgeMs);
  }

  setPersonalizedFeed(value: PersonalizedFeedPage, expectedScope?: string): void {
    if (expectedScope !== undefined && expectedScope !== this.#scope) return;
    this.#personalizedFeed.set(this.#scope, { value, at: Date.now() });
    this.#schedulePersist();
  }

  getHotTopics(): HotTopicItem[] | null {
    const entry = this.#hotTopics.get(this.#scope);
    return entry ? entry.value : null;
  }

  isFreshHotTopics(maxAgeMs = TTL_MS): boolean {
    return isFreshEntry(this.#hotTopics.get(this.#scope), maxAgeMs);
  }

  setHotTopics(value: HotTopicItem[], expectedScope?: string): void {
    if (expectedScope !== undefined && expectedScope !== this.#scope) return;
    this.#hotTopics.set(this.#scope, { value: value.slice(0, PERSIST_HOT_TOPICS), at: Date.now() });
    this.#schedulePersist();
  }

  getBookmarks(): BookmarksSnapshot | null {
    const entry = this.#bookmarks.get(this.#scope);
    return entry ? entry.value : null;
  }

  isFreshBookmarks(maxAgeMs = TTL_MS): boolean {
    return isFreshEntry(this.#bookmarks.get(this.#scope), maxAgeMs);
  }

  setBookmarks(value: BookmarksSnapshot, expectedScope?: string): void {
    if (expectedScope !== undefined && expectedScope !== this.#scope) return;
    const official = value.official.slice(0, PERSIST_BOOKMARKS_ITEMS);
    const truncatedOfficial = value.official.length > official.length;
    this.#bookmarks.set(this.#scope, {
      value: {
        local: value.local.slice(0, PERSIST_BOOKMARKS_ITEMS),
        official,
        offset: truncatedOfficial ? official.length : value.offset,
        more: value.more || truncatedOfficial,
      },
      at: Date.now(),
    });
    this.#schedulePersist();
  }

  clearBookmarks(): void {
    this.#bookmarks.delete(this.#scope);
    this.#schedulePersist();
  }

  getHistory(): ReadHistoryItem[] | null {
    const entry = this.#history.get(this.#scope);
    return entry ? entry.value : null;
  }

  isFreshHistory(maxAgeMs = TTL_MS): boolean {
    return isFreshEntry(this.#history.get(this.#scope), maxAgeMs);
  }

  setHistory(value: ReadHistoryItem[], expectedScope?: string): void {
    if (expectedScope !== undefined && expectedScope !== this.#scope) return;
    this.#history.set(this.#scope, { value: value.slice(0, PERSIST_HISTORY_ITEMS), at: Date.now() });
    this.#schedulePersist();
  }

  clearHistory(): void {
    this.#history.delete(this.#scope);
    this.#schedulePersist();
  }

  getReviews(): ReviewQueueItem[] | null {
    const entry = this.#reviews.get(this.#scope);
    return entry ? entry.value : null;
  }

  isFreshReviews(maxAgeMs = TTL_MS): boolean {
    return isFreshEntry(this.#reviews.get(this.#scope), maxAgeMs);
  }

  setReviews(value: ReviewQueueItem[], expectedScope?: string): void {
    if (expectedScope !== undefined && expectedScope !== this.#scope) return;
    this.#reviews.set(this.#scope, { value: value.slice(0, PERSIST_REVIEWS_ITEMS), at: Date.now() });
    this.#schedulePersist();
  }

  getPresets(): RulePreset[] | null {
    const entry = this.#presets.get(this.#scope);
    return entry ? entry.value : null;
  }

  isFreshPresets(maxAgeMs = TTL_MS): boolean {
    return isFreshEntry(this.#presets.get(this.#scope), maxAgeMs);
  }

  setPresets(value: RulePreset[], expectedScope?: string): void {
    if (expectedScope !== undefined && expectedScope !== this.#scope) return;
    this.#presets.set(this.#scope, { value: value.slice(0, PERSIST_PRESETS_ITEMS), at: Date.now() });
    this.#schedulePersist();
  }

  getPatrolRaw(): PatrolStatus | null {
    const entry = this.#patrolRaw.get(this.#scope);
    return entry ? entry.value : null;
  }

  isFreshPatrolRaw(maxAgeMs = TTL_MS): boolean {
    return isFreshEntry(this.#patrolRaw.get(this.#scope), maxAgeMs);
  }

  setPatrolRaw(value: PatrolStatus, expectedScope?: string): void {
    if (expectedScope !== undefined && expectedScope !== this.#scope) return;
    this.#patrolRaw.set(this.#scope, { value, at: Date.now() });
    this.#schedulePersist();
  }

  getAuditLogs(): AuditEvent[] | null {
    const entry = this.#auditLogs.get(this.#scope);
    return entry ? entry.value : null;
  }

  isFreshAuditLogs(maxAgeMs = TTL_MS): boolean {
    return isFreshEntry(this.#auditLogs.get(this.#scope), maxAgeMs);
  }

  setAuditLogs(value: AuditEvent[], expectedScope?: string): void {
    if (expectedScope !== undefined && expectedScope !== this.#scope) return;
    this.#auditLogs.set(this.#scope, { value: value.slice(0, PERSIST_AUDIT_LOGS), at: Date.now() });
    this.#schedulePersist();
  }

  getMeProfile(): UserCard | null {
    const entry = this.#meProfile.get(this.#scope);
    return entry ? entry.value : null;
  }

  isFreshMeProfile(): boolean {
    return isFreshEntry(this.#meProfile.get(this.#scope));
  }

  setMeProfile(value: UserCard, expectedScope?: string): void {
    if (expectedScope !== undefined && expectedScope !== this.#scope) return;
    this.#meProfile.set(this.#scope, { value, at: Date.now() });
    this.#schedulePersist();
  }
}

export const swrCache = new SwrCache();
