import { ApiError, api, errorText, type PatrolStatus } from '../api';
import { getBeijingDateKey, sanitizeSignForumsForDate } from '../utils/beijing-date';
import type {
  Account,
  AssistantConfig,
  AuthorBrief,
  BatchBanJob,
  Forum,
  LoopBanTask,
  LoreEntry,
  MessageUnreadSummary,
  ModelProvider,
  ModerationRemindersSummary,
  NotificationChannel,
  NotificationRoute,
  OfficialNoticeItem,
  ReviewQueueItem,
  RulePreset,
  SignForumListSnapshot,
  TextCleaner,
  ThreadSummary,
  UserLocalNote,
} from '../types';
import { loadScopedPref, saveScopedPref } from '../utils/storage';
import { portraitUrl } from '../utils/links';
import {
  noticeSeenKey,
  type NoticeKey,
  readAppealBaseline,
  readSeenNotices,
  saveAppealBaseline,
  unreadBazhuCount,
  updateAppealBaseline,
  writeSeenNotices,
} from './notice-read-state';
import { events } from './events';
import { progress } from './progress.svelte';
import { Resource, upsert } from './resource.svelte';
import { swrCache } from './swr-cache';
import { browse } from './browse.svelte';
import { workspace } from './workspace.svelte';
import { connection } from './connection.svelte';
import { ui } from './ui.svelte';

export interface PatrolLine {
  id: number;
  at: number;
  fid: number;
  fname: string;
  level: string;
  message: string;
  tid: number | null;
  pid: number | null;
}

/** 规则试跑面板的输入，可由逛贴流任意内容送入 */
export interface RuleSample {
  forum: string;
  title: string;
  parent: string;
  content: string;
  author: string;
  level: number;
  ip: string;
}

export interface RecentForum {
  fid: number;
  fname: string;
  avatar: string;
  level: number;
  at: number;
}

export interface WhitelistEntry {
  portrait: string;
  name: string;
  avatar_url: string;
  alias: string;
  memo: string;
  color: string;
  updated_at: number;
}

const WHITELIST_KEY = 'whitelist:v1';
const WHITELIST_LEGACY_KEYS = ['tp.tp:whitelist:v1', 'tp:whitelist:v1'] as const;

export interface UserSeed {
  portrait: string;
  nick_name?: string;
  user_name?: string;
  avatar_url?: string;
  level?: number;
  ip_location?: string;
  is_svip?: boolean;
  is_bawu?: boolean;
  local_note?: UserLocalNote | null;
}

export interface ForumSeed {
  fid: number;
  fname: string;
  avatar_url?: string;
  member_count?: number;
  post_count?: number;
  user_level?: number;
  is_sign_in?: boolean;
}

const RECENT_FORUMS_KEY = 'recent_forums';
const RECENT_FORUMS_LEGACY_KEYS = ['tp.tp.recent_forums', 'tp.recent_forums'] as const;
const MAX_RECENT_FORUMS = 12;

export const emptySample = (): RuleSample => ({
  forum: '',
  title: '',
  parent: '',
  content: '',
  author: '',
  level: 1,
  ip: '',
});

const emptyMessageSummary = (): MessageUnreadSummary & { unread_bazhu?: number } => ({
  reply_me: 0,
  at_me: 0,
  agree: 0,
  fans: 0,
  bookmark: 0,
  private_msg: null,
  total: 0,
  unread_bazhu: 0,
});

const initialMessageSummary = swrCache.getMessageSummary();

class DataStore {
  accounts = new Resource<Account[]>(() => api.accounts(), []);
  forums = new Resource<Forum[]>(
    () => api.forums(),
    [],
    (value) => {
      swrCache.setForums(value, this.#forumsScope);
    },
  );
  reviews = new Resource<ReviewQueueItem[]>(
    () => api.reviews('pending'),
    [],
    (value) => {
      swrCache.setReviews(value, this.#forumsScope);
    },
  );
  presets = new Resource<RulePreset[]>(
    () => api.presets(),
    [],
    (value) => {
      swrCache.setPresets(value, this.#forumsScope);
    },
  );
  lore = new Resource<LoreEntry[]>(() => api.lore(), []);
  cleaners = new Resource<TextCleaner[]>(() => api.cleaners(), []);
  jobs = new Resource<BatchBanJob[]>(() => api.batchJobs(), []);
  loops = new Resource<LoopBanTask[]>(() => api.loopBans(), []);
  providers = new Resource<ModelProvider[]>(() => api.providers(), []);
  assistant = new Resource<AssistantConfig | null>(() => api.assistantConfig(), null);
  channels = new Resource<NotificationChannel[]>(() => api.channels(), []);
  routes = new Resource<NotificationRoute[]>(() => api.routes(), []);

  /** 刚编辑过的备注，优先于列表里随帖子带回来的旧值 */
  notes = $state<Record<string, UserLocalNote>>({});
  /** 本地索引的保护名单（白名单），与服务端备注同步并持久化 */
  whitelist = $state<WhitelistEntry[]>(loadScopedPref<WhitelistEntry[]>(swrCache.scope, WHITELIST_KEY, [], WHITELIST_LEGACY_KEYS));
  /** 当前会话内刚删除的整帖 tid，供贴吧列表立即移除 */
  deletedTids = $state<number[]>([]);
  /** 本地「我的足迹」：最近访问的 12 个贴吧，持久化至 localStorage */
  recentForums = $state<RecentForum[]>(loadScopedPref<RecentForum[]>(swrCache.scope, RECENT_FORUMS_KEY, [], RECENT_FORUMS_LEGACY_KEYS));
  /** 0ms 种子透传缓存：点击列表/头像时立即写入，目标页/抽屉首帧瞬出 */
  userSeeds = $state<Record<string, UserSeed>>({});
  forumSeeds = $state<Record<number, ForumSeed>>({});
  threadSeeds = $state<Record<number, ThreadSummary>>({});
  /** 吧内限定搜索上下文（Topbar 与 SearchView 共享 [某吧 ×] 胶囊） */
  searchForumScope = $state<{ fid?: number; fname: string } | null>(null);
  searchQuery = $state('');
  /** 外部打开搜索页时指定的初始分栏（如「添加贴吧」直达搜吧） */
  searchInitialTab = $state<'all' | 'forums' | 'posts' | 'users' | null>(null);
  /** 每次要求搜索页重新聚焦输入框时自增（兼容 keep-alive 标签页） */
  searchFocusNonce = $state(0);
  /** 全量关注吧签到快照（GET /api/sign/forums，带本地缓存） */
  signForums = $state<SignForumListSnapshot | null>(swrCache.getSignForums());
  signForumsLoading = $state(false);
  signForumsRefreshing = $state(false);
  #signForumsSeq = 0;
  #idleTimer: ReturnType<typeof setTimeout> | null = null;
  patrolRaw = $state<PatrolStatus | null>(null);
  readonly patrolStatus = $derived(
    this.patrolRaw ? { ...this.patrolRaw, running: !this.patrolRaw.paused } : null,
  );
  patrolLog = $state<PatrolLine[]>([]);
  sample = $state<RuleSample>(emptySample());
  /** 每次送入新内容自增，试跑面板据此滚动到可见处 */
  sampleSeq = $state(0);

  readonly managed = $derived(this.forums.value.filter((f) => f.bawu_role !== 'none'));
  readonly followed = $derived(this.forums.value.filter((f) => f.bawu_role === 'none'));
  /** 只要存在已确认吧务吧，或贴吧身份校验暂未完成（避免网络抖动误隐藏吧务入口），就保留吧务视图 */
  readonly hasModSurface = $derived(
    this.accounts.value.length > 0 &&
      this.forums.value.some((f) => f.bawu_role !== 'none' || f.mod_check_status === 'unknown'),
  );
  readonly showModTools = $derived(this.hasModSurface && !ui.hideModTools);
  readonly defaultAccount = $derived(
    this.accounts.value.find((a) => a.is_default) ?? this.accounts.value[0] ?? null,
  );
  readonly pending = $derived(
    this.reviews.loaded ? this.reviews.value.length : (connection.health?.pending_reviews ?? 0),
  );

  messageSummary = $state<MessageUnreadSummary & { unread_bazhu?: number }>(
    initialMessageSummary ?? emptyMessageSummary(),
  );
  messageSummaryLoaded = $state(initialMessageSummary !== null);
  messageSummaryError = $state<string | null>(null);
  messageAuthExpired = $state(false);
  messageRateLimited = $state(false);
  messageSummarySeq = 0;
  notices = $state<OfficialNoticeItem[]>(swrCache.getNotices()?.items ?? []);
  noticesLoaded = $state(swrCache.getNotices() !== null);
  noticesLoading = $state(false);
  noticesError = $state<string | null>(null);
  #noticesRequest: Promise<void> | null = null;
  #seenNotices = $state(readSeenNotices(swrCache.scope));
  #appealBaseline = $state(readAppealBaseline(swrCache.scope));
  moderationReminders = $state<ModerationRemindersSummary | null>(null);
  #signForumsDateCst: string | null = swrCache.getSignForums() ? getBeijingDateKey() : null;
  #remindersAt = 0;
  #remindersSeq = 0;
  #patrolStatusAt = 0;
  #patrolStatusSeq = 0;
  #remindersListenerBound = false;
  #scopeEpoch = 0;
  #forumsScope = swrCache.scope;
  #verifyModInflight = new Map<string, Promise<Forum | null>>();
  #verifyModDone = new Set<string>();

  readonly unreadBazhu = $derived(unreadBazhuCount(
    this.notices, this.moderationReminders?.forums ?? [], this.#seenNotices.bazhu, this.#appealBaseline,
  ));
  readonly unreadMessages = $derived(
    this.messageSummary.reply_me + this.messageSummary.at_me + this.unreadBazhu,
  );
  readonly hasManagedForums = $derived(this.accounts.value.length > 0 && this.managed.length > 0);
  readonly knownPendingAppeals = $derived(
    this.hasManagedForums && this.moderationReminders ? this.moderationReminders.total_pending_appeals : 0,
  );
  readonly totalModTodos = $derived(this.pending + this.knownPendingAppeals);

  #lineSeq = 0;
  #syncTimer: ReturnType<typeof setTimeout> | null = null;
  #msgTimer: ReturnType<typeof setTimeout> | null = null;
  #msgListenerBound = false;
  #all = [
    this.accounts,
    this.forums,
    this.reviews,
    this.presets,
    this.lore,
    this.cleaners,
    this.jobs,
    this.loops,
    this.providers,
    this.assistant,
    this.channels,
    this.routes,
  ];

  constructor() {
    events.onReconnect = () => {
      if (this.#syncTimer) clearTimeout(this.#syncTimer);
      this.#syncTimer = setTimeout(() => {
        this.#syncTimer = null;
        this.syncCore();
      }, 600);
    };
    events.on('review_added', (item) => {
      if (item.status === 'pending') this.reviews.value = upsert(this.reviews.value, item);
    });
    events.on('batch_progress', (job) => {
      const before = this.jobs.value.find((j) => j.id === job.id)?.status;
      this.jobs.value = upsert(this.jobs.value, job, true);
      const finished = job.status === 'completed' || job.status === 'partial_failed';
      if (finished && before !== job.status) {
        ui.toast(
          job.failed ? `批量封禁结束：${job.failed} 人失败` : `批量封禁完成，共 ${job.total} 人`,
          job.failed ? 'danger' : 'success',
        );
      }
    });
    events.on('patrol_log', (line) => {
      this.patrolLog = [{ ...line, id: ++this.#lineSeq, at: Date.now() }, ...this.patrolLog].slice(0, 200);
    });
    events.on('account_updated', (patch) => {
      this.accounts.value = this.accounts.value.map((acc) =>
        acc.id === patch.account_id
          ? { ...acc, is_svip: patch.is_svip, max_block_days: patch.max_block_days }
          : acc,
      );
    });
    progress.bind(() => {
      void this.loadForumsAndReminders(true);
      void progress.loadSignStatus();
    });
  }

  loadNotices(accountId = this.defaultAccount?.id): Promise<void> {
    if (!accountId || accountId !== swrCache.scope) return Promise.resolve();
    if (this.#noticesRequest) return this.#noticesRequest;
    this.noticesLoading = true;
    this.noticesError = null;
    const request = api.officialNotices(accountId)
      .then((page) => {
        if (this.#noticesRequest !== request) return;
        this.notices = page.items;
        this.noticesLoaded = true;
        swrCache.setNotices(page, accountId);
      })
      .catch((error) => {
        if (this.#noticesRequest === request) this.noticesError = errorText(error);
      })
      .finally(() => {
        if (this.#noticesRequest !== request) return;
        this.#noticesRequest = null;
        this.noticesLoading = false;
      });
    this.#noticesRequest = request;
    return request;
  }

  seenNoticeKeys(key: NoticeKey): string[] {
    return this.#seenNotices[key];
  }

  markNoticesSeen(key: NoticeKey, notices: OfficialNoticeItem[]): void {
    const scope = swrCache.scope;
    const previous = this.#seenNotices[key];
    const seen = new Set(previous);
    const unreadKeys = notices.map(noticeSeenKey).filter((id) => !seen.has(id));
    if (unreadKeys.length > 0) {
      this.#seenNotices = { ...this.#seenNotices, [key]: [...new Set([...previous, ...unreadKeys])].slice(-300) };
      writeSeenNotices(scope, this.#seenNotices);
    }
    if (key === 'bazhu') {
      this.#appealBaseline = updateAppealBaseline(
        this.#appealBaseline, this.moderationReminders?.forums ?? [], true,
      );
      saveAppealBaseline(scope, this.#appealBaseline);
    }
  }

  /** 单个贴吧尚未查看的待审申诉增量（用于吧内「吧务」按钮红点；看后归零，有新申诉才重亮） */
  unreadAppealsForForum(fid: number): number {
    const pending =
      this.moderationReminders?.forums.find((item) => item.fid === fid)?.pending_appeals ?? 0;
    return Math.max(0, pending - (this.#appealBaseline[fid] ?? 0));
  }

  /** 进入某贴吧「吧务/申诉」查看后记录当前待审基线，消掉吧内与消息里的对应红点 */
  markForumAppealsSeen(fid: number): void {
    const pending =
      this.moderationReminders?.forums.find((item) => item.fid === fid)?.pending_appeals ?? 0;
    const prev = this.#appealBaseline[fid] ?? 0;
    if (pending <= 0) {
      if (!(fid in this.#appealBaseline)) return;
      const next = { ...this.#appealBaseline };
      delete next[fid];
      this.#appealBaseline = next;
      saveAppealBaseline(swrCache.scope, next);
      return;
    }
    if (prev === pending) return;
    const next = { ...this.#appealBaseline, [fid]: pending };
    this.#appealBaseline = next;
    saveAppealBaseline(swrCache.scope, next);
  }

  async loadMessageSummary(opts?: { forceRefresh?: boolean; accountId?: string }): Promise<void> {
    if (!this.accounts.value.length) {
      this.resetMessages();
      return;
    }
    const seq = ++this.messageSummarySeq;
    const accountId = opts?.accountId ?? this.defaultAccount?.id;
    const expectedScope = accountId ?? swrCache.scope;
    void this.loadNotices(accountId);
    try {
      const summary = await api.messageSummary({ accountId, forceRefresh: opts?.forceRefresh });
      if (seq !== this.messageSummarySeq) return;
      this.messageSummary = summary;
      this.messageSummaryLoaded = true;
      this.messageSummaryError = null;
      this.messageAuthExpired = false;
      this.messageRateLimited = false;
      swrCache.setMessageSummary(summary, expectedScope);
    } catch (error) {
      if (seq !== this.messageSummarySeq) return;
      if (error instanceof ApiError && error.code === 'auth_expired') {
        this.messageAuthExpired = true;
        this.messageSummaryError = error.message || '账号登录已失效，请重新登录';
        this.stopMessagePolling();
        return;
      }
      if (error instanceof ApiError && (error.code === 'rate_limited' || error.status === 429)) {
        this.messageRateLimited = true;
        this.messageSummaryError = error.message || '请求过于频繁，已暂缓自动刷新';
        this.stopMessagePolling();
        return;
      }
      if (error instanceof ApiError && error.code === 'cancelled') return;
      this.messageSummaryError = errorText(error);
    }
  }

  resetMessages(): void {
    this.messageSummarySeq++;
    this.#noticesRequest = null;
    this.notices = [];
    this.noticesLoaded = false;
    this.noticesLoading = false;
    this.noticesError = null;
    this.messageSummary = emptyMessageSummary();
    this.messageSummaryLoaded = false;
    this.messageSummaryError = null;
    this.messageAuthExpired = false;
    this.messageRateLimited = false;
    this.stopMessagePolling();
  }

  #hydrateMessageSummary(): void {
    const scope = swrCache.scope;
    const notices = swrCache.getNotices();
    this.#seenNotices = readSeenNotices(scope);
    this.#appealBaseline = readAppealBaseline(scope);
    this.notices = notices?.items ?? [];
    this.noticesLoaded = notices !== null;
    const cached = swrCache.getMessageSummary();
    if (!cached) return;
    this.messageSummary = cached;
    this.messageSummaryLoaded = true;
  }

  #bindRemindersVisibility(): void {
    if (this.#remindersListenerBound || typeof document === 'undefined') return;
    this.#remindersListenerBound = true;
    document.addEventListener('visibilitychange', () => {
      if (document.visibilityState !== 'visible') return;
      if (this.hasManagedForums) {
        void this.refreshModerationReminders(false);
      }
      if (this.ensureSignForumsDateCurrent() && this.accounts.value.length > 0) {
        void this.loadSignForums(true);
      }
    });
  }

  async refreshModerationReminders(forceRefresh = false): Promise<void> {
    this.#bindRemindersVisibility();
    if (!this.hasManagedForums) {
      this.#remindersSeq++;
      this.moderationReminders = null;
      this.#remindersAt = 0;
      return;
    }
    if (!forceRefresh) {
      if (typeof document !== 'undefined' && document.visibilityState !== 'visible') return;
      if (this.#remindersAt > 0 && Date.now() - this.#remindersAt < 120_000) return;
    }
    const mine = ++this.#remindersSeq;
    const epoch = this.#scopeEpoch;
    try {
      const res = await api.moderation.reminders(forceRefresh ? { refresh: true } : undefined);
      if (mine !== this.#remindersSeq || epoch !== this.#scopeEpoch) return;
      if (!this.hasManagedForums) {
        this.moderationReminders = null;
        return;
      }
      this.moderationReminders = res;
      this.#appealBaseline = updateAppealBaseline(this.#appealBaseline, res.forums);
      saveAppealBaseline(swrCache.scope, this.#appealBaseline);
      this.#remindersAt = Date.now();
    } catch {
      // 官方申诉待办静默降级，绝不伪造 0 或弹出报错轰炸
    }
  }

  /** 切换/增删账号时先切 SWR 作用域并清空账号维度内存态，杜绝旧账号迟到响应串号 */
  resetForAccountSwitch(nextScope: string): void {
    this.#scopeEpoch += 1;
    if (this.#idleTimer) {
      clearTimeout(this.#idleTimer);
      this.#idleTimer = null;
    }
    this.#remindersSeq += 1;
    this.#signForumsSeq += 1;
    this.messageSummarySeq += 1;
    this.#verifyModInflight.clear();
    this.#verifyModDone.clear();

    swrCache.setScope(nextScope);
    browse.syncScope(nextScope);
    workspace.syncScope(nextScope);
    this.#forumsScope = nextScope;
    this.whitelist = loadScopedPref<WhitelistEntry[]>(nextScope, WHITELIST_KEY, [], WHITELIST_LEGACY_KEYS);
    this.recentForums = loadScopedPref<RecentForum[]>(nextScope, RECENT_FORUMS_KEY, [], RECENT_FORUMS_LEGACY_KEYS);

    this.forums.reset();
    this.reviews.reset();
    this.presets.reset();
    progress.reset();
    this.notes = {};
    this.userSeeds = {};
    this.forumSeeds = {};
    this.threadSeeds = {};
    this.patrolRaw = null;
    this.#patrolStatusAt = 0;
    this.#patrolStatusSeq += 1;
    this.moderationReminders = null;
    this.#remindersAt = 0;
    this.deletedTids = [];
    this.signForumsLoading = false;
    this.signForumsRefreshing = false;
    this.#signForumsDateCst = null;
    this.resetMessages();
    this.#hydrateMessageSummary();

    this.forums.prime(swrCache.getForums());
    this.reviews.prime(swrCache.getReviews());
    this.presets.prime(swrCache.getPresets());
    this.signForums = swrCache.getSignForums();
    this.patrolRaw = swrCache.getPatrolRaw();
  }

  /** 按需核验指定贴吧的吧务身份（带 scope+fid 去重，避免冷启动误降级与重复请求） */
  verifyForumMod(fid: number, force = false): Promise<Forum | null> {
    if (!fid || !Number.isFinite(fid)) return Promise.resolve(null);
    const scope = swrCache.scope;
    const epoch = this.#scopeEpoch;
    const key = `${scope}:${fid}`;
    if (!force && this.#verifyModDone.has(key)) {
      return Promise.resolve(this.forum(fid) ?? null);
    }
    const existing = this.#verifyModInflight.get(key);
    if (existing) return existing;

    const req = api
      .verifyForumMod(fid)
      .then((verified) => {
        if (this.#scopeEpoch !== epoch || swrCache.scope !== scope) return null;
        this.#verifyModDone.add(key);
        const idx = this.forums.value.findIndex((f) => Number(f.fid) === Number(verified.fid));
        // 未关注且非吧务的贴吧仅返回核验结果，不写入本地关注列表
        const nextList =
          idx >= 0
            ? this.forums.value.map((f, i) => (i === idx ? verified : f))
            : verified.bawu_role !== 'none'
              ? [...this.forums.value, verified]
              : this.forums.value;
        if (nextList !== this.forums.value) {
          this.forums.value = nextList;
          swrCache.setForums(nextList, scope);
        }
        if (!this.forums.loaded) this.forums.loaded = true;
        this.forums.error = null;
        if (this.hasManagedForums) {
          void this.refreshModerationReminders(false);
        }
        return verified;
      })
      .catch((error) => {
        if (this.#scopeEpoch === epoch && swrCache.scope === scope) {
          this.#verifyModDone.add(key);
        }
        throw error;
      })
      .finally(() => {
        if (this.#verifyModInflight.get(key) === req) {
          this.#verifyModInflight.delete(key);
        }
      });

    this.#verifyModInflight.set(key, req);
    return req;
  }

  loadForumsAndReminders(forceReminders = false): Promise<void> {
    const epoch = this.#scopeEpoch;
    const scope = swrCache.scope;
    this.#forumsScope = scope;
    return this.forums.load().then(() => {
      if (this.#scopeEpoch !== epoch || swrCache.scope !== scope) return;
      if (this.hasManagedForums) {
        void this.refreshModerationReminders(forceReminders);
      } else {
        this.moderationReminders = null;
        this.#remindersAt = 0;
      }
    });
  }

  #scheduleMessagePoll(): void {
    this.stopMessagePolling();
    if (typeof document === 'undefined' || document.visibilityState !== 'visible') return;
    if (!this.accounts.value.length || this.messageAuthExpired || this.messageRateLimited) return;
    const delay = 180_000 + Math.floor(Math.random() * 36_000);
    this.#msgTimer = setTimeout(() => {
      this.#msgTimer = null;
      if (document.visibilityState === 'visible' && this.accounts.value.length > 0 && !this.messageAuthExpired && !this.messageRateLimited) {
        if (this.hasManagedForums) void this.refreshModerationReminders(false);
        void this.loadMessageSummary().finally(() => this.#scheduleMessagePoll());
      }
    }, delay);
  }

  stopMessagePolling(): void {
    if (this.#msgTimer) {
      clearTimeout(this.#msgTimer);
      this.#msgTimer = null;
    }
  }

  startMessagePolling(): void {
    if (!this.#msgListenerBound && typeof document !== 'undefined') {
      this.#msgListenerBound = true;
      document.addEventListener('visibilitychange', () => {
        if (document.visibilityState === 'visible') {
          this.#scheduleMessagePoll();
        } else {
          this.stopMessagePolling();
        }
      });
    }
    this.#scheduleMessagePoll();
  }

  /** 实时连接恢复后轻量同步核心列表，保持多端状态一致 */
  syncCore(): void {
    const epoch = this.#scopeEpoch;
    void this.accounts.load().then(() => {
      if (this.#scopeEpoch !== epoch) return;
      const nextScope = this.defaultAccount?.id ?? 'guest';
      if (nextScope !== swrCache.scope) {
        this.resetForAccountSwitch(nextScope);
      } else {
        this.#forumsScope = nextScope;
        this.signForums = swrCache.getSignForums();
      }
      void this.loadForumsAndReminders(false);
      void this.reviews.load();
      void this.loadPatrolStatus();
      if (this.accounts.value.length > 0) {
        void this.loadMessageSummary();
        void progress.loadSignStatus();
        this.startMessagePolling();
      } else {
        this.resetMessages();
      }
    });
  }

  /** 首次连上或切换服务器：严格先拉账号确定 scope，再 prime 与拉取贴吧/提醒 */
  boot(): void {
    this.#scopeEpoch += 1;
    const epoch = this.#scopeEpoch;
    if (this.#idleTimer) {
      clearTimeout(this.#idleTimer);
      this.#idleTimer = null;
    }
    this.#remindersSeq += 1;
    this.#signForumsSeq += 1;
    this.#patrolStatusSeq += 1;
    this.#patrolStatusAt = 0;
    this.messageSummarySeq += 1;
    this.#verifyModInflight.clear();
    this.#verifyModDone.clear();

    for (const resource of this.#all) resource.reset();
    progress.reset();
    this.notes = {};
    this.userSeeds = {};
    this.forumSeeds = {};
    this.threadSeeds = {};
    this.signForums = null;
    this.signForumsLoading = false;
    this.signForumsRefreshing = false;
    this.#signForumsDateCst = null;
    this.patrolRaw = null;
    this.patrolLog = [];
    this.moderationReminders = null;
    this.#remindersAt = 0;
    this.deletedTids = [];
    this.resetMessages();

    // 0ms 冷启动预热：若上次作用域已恢复，在账号列表返回前先同步 prime 持久化快照
    const initialScope = swrCache.scope;
    this.#forumsScope = initialScope;
    if (initialScope && initialScope !== 'guest') {
      this.whitelist = loadScopedPref<WhitelistEntry[]>(initialScope, WHITELIST_KEY, [], WHITELIST_LEGACY_KEYS);
      this.recentForums = loadScopedPref<RecentForum[]>(initialScope, RECENT_FORUMS_KEY, [], RECENT_FORUMS_LEGACY_KEYS);
      this.forums.prime(swrCache.getForums());
      this.reviews.prime(swrCache.getReviews());
      this.presets.prime(swrCache.getPresets());
      this.signForums = swrCache.getSignForums();
      this.patrolRaw = swrCache.getPatrolRaw();
      this.#hydrateMessageSummary();
    }

    // 第一层：拉取账号确认 SWR 作用域；若与冷启动预测作用域不同则无缝切换重水合
    void this.accounts.load().then(() => {
      if (this.#scopeEpoch !== epoch) return;
      const scope = this.defaultAccount?.id ?? 'guest';
      if (scope !== swrCache.scope) {
        swrCache.setScope(scope);
        browse.syncScope(scope);
        workspace.syncScope(scope);
        this.#forumsScope = scope;
        this.forums.reset();
        this.reviews.reset();
        this.presets.reset();
        this.patrolRaw = null;
        this.#patrolStatusAt = 0;
        this.resetMessages();
        this.whitelist = loadScopedPref<WhitelistEntry[]>(scope, WHITELIST_KEY, [], WHITELIST_LEGACY_KEYS);
        this.recentForums = loadScopedPref<RecentForum[]>(scope, RECENT_FORUMS_KEY, [], RECENT_FORUMS_LEGACY_KEYS);
        this.forums.prime(swrCache.getForums());
        this.reviews.prime(swrCache.getReviews());
        this.presets.prime(swrCache.getPresets());
        this.signForums = swrCache.getSignForums();
        this.patrolRaw = swrCache.getPatrolRaw();
        this.#hydrateMessageSummary();
      } else {
        this.#forumsScope = scope;
        browse.syncScope(scope);
        workspace.syncScope(scope);
        if (!this.forums.loaded) this.forums.prime(swrCache.getForums());
        if (!this.reviews.loaded) this.reviews.prime(swrCache.getReviews());
        if (!this.presets.loaded) this.presets.prime(swrCache.getPresets());
        if (!this.signForums) this.signForums = swrCache.getSignForums();
        if (!this.patrolRaw) this.patrolRaw = swrCache.getPatrolRaw();
        if (!this.messageSummaryLoaded) this.#hydrateMessageSummary();
      }
      void this.loadForumsAndReminders(false);
      if (this.accounts.value.length > 0) {
        this.startMessagePolling();
        // 第二层：次要视图数据（消息未读数、签到汇总、签到列表、热点榜、待审箱、巡检状态）在空闲时懒加载
        this.#scheduleSecondaryBoot();
      }
    });
  }

  #scheduleSecondaryBoot(): void {
    const epoch = this.#scopeEpoch;
    const scope = swrCache.scope;
    const run = () => {
      this.#idleTimer = null;
      if (this.#scopeEpoch !== epoch || swrCache.scope !== scope) return;
      if (!this.accounts.value.length) return;
      void this.loadMessageSummary();
      void progress.loadSignStatus();
      if (!swrCache.isFreshSignForums()) {
        void this.loadSignForums().catch(() => {});
      }
      if (!swrCache.isFreshHotTopics()) {
        void api
          .hotTopics()
          .then((res) => {
            if (this.#scopeEpoch !== epoch || swrCache.scope !== scope) return;
            swrCache.setHotTopics(res.slice(0, 30), scope);
          })
          .catch(() => {});
      }
      if (this.hasManagedForums) {
        void this.reviews.load();
        void this.loadPatrolStatus();
      }
    };
    if (typeof window !== 'undefined' && 'requestIdleCallback' in window) {
      const w = window as Window & { requestIdleCallback: (cb: () => void, opts?: { timeout: number }) => number };
      w.requestIdleCallback(run, { timeout: 1200 });
    } else {
      this.#idleTimer = setTimeout(run, 350);
    }
  }

  /** 跨北京时间零点时立刻剥离内存中的昨日已签标记，避免隔夜驻留后误显“已签” */
  ensureSignForumsDateCurrent(nowMs: number = Date.now()): boolean {
    const todayCst = getBeijingDateKey(nowMs);
    if (!this.signForums || !this.#signForumsDateCst || this.#signForumsDateCst === todayCst) {
      return false;
    }
    const { snapshot } = sanitizeSignForumsForDate(
      this.signForums,
      Date.parse(`${this.#signForumsDateCst}T00:00:00+08:00`),
      nowMs,
    );
    this.signForums = snapshot;
    this.#signForumsDateCst = todayCst;
    return true;
  }

  async loadSignForums(forceRefresh = false): Promise<SignForumListSnapshot | null> {
    if (!this.accounts.value.length) {
      this.signForums = null;
      this.#signForumsDateCst = null;
      return null;
    }
    const rolledOver = this.ensureSignForumsDateCurrent();
    const cached = swrCache.getSignForums();
    if (cached && !this.signForums) {
      this.signForums = cached;
      this.#signForumsDateCst = getBeijingDateKey();
    }
    const mustRefresh = forceRefresh || rolledOver;
    if (cached && !mustRefresh) {
      this.signForumsRefreshing = true;
    } else if (!this.signForums) {
      this.signForumsLoading = true;
    }
    const scope = swrCache.scope;
    const epoch = this.#scopeEpoch;
    const mine = ++this.#signForumsSeq;
    try {
      const snap = await api.getSignForums(mustRefresh);
      if (mine !== this.#signForumsSeq || epoch !== this.#scopeEpoch || swrCache.scope !== scope) {
        return null;
      }
      this.signForums = snap;
      this.#signForumsDateCst = getBeijingDateKey();
      swrCache.setSignForums(snap, scope);
      return snap;
    } catch {
      return this.signForums;
    } finally {
      if (mine === this.#signForumsSeq) {
        this.signForumsLoading = false;
        this.signForumsRefreshing = false;
      }
    }
  }

  markForumSigned(fid: number): void {
    this.ensureSignForumsDateCurrent();
    swrCache.patchSignForum(fid, true);
    if (!this.signForums) return;
    let matched = false;
    const nextForums = this.signForums.forums.map((f) => {
      if (Number(f.fid) !== fid) return f;
      matched = true;
      return { ...f, is_sign_in: true };
    });
    if (matched) {
      this.signForums = { ...this.signForums, forums: nextForums };
      this.#signForumsDateCst = getBeijingDateKey();
    }
  }

  recordForumVisit(forum: { fid: number; fname: string; avatar?: string; level?: number }): void {
    if (!forum.fid || !forum.fname) return;
    const cleanName = forum.fname.replace(/吧$/, '');
    const avatar = forum.avatar ?? '';
    const level = forum.level ?? 0;
    const head = this.recentForums[0];
    if (
      head &&
      head.fid === forum.fid &&
      head.fname === cleanName &&
      head.avatar === avatar &&
      head.level === level
    ) {
      return;
    }
    const entry: RecentForum = {
      fid: forum.fid,
      fname: cleanName,
      avatar,
      level,
      at: Date.now(),
    };
    const next = [entry, ...this.recentForums.filter((f) => f.fid !== entry.fid)].slice(
      0,
      MAX_RECENT_FORUMS,
    );
    this.recentForums = next;
    saveScopedPref(swrCache.scope, RECENT_FORUMS_KEY, next);
  }

  seedUser(seed: UserSeed): void {
    const portraitKey = seed.portrait ? seed.portrait.split('?')[0].trim() : '';
    const userNameKey = seed.user_name?.trim() ?? '';
    const primaryKey = portraitKey || userNameKey;
    if (!primaryKey) return;

    const prev =
      this.userSeeds[primaryKey] ??
      (portraitKey ? this.userSeeds[portraitKey] : undefined) ??
      (userNameKey ? this.userSeeds[userNameKey] : undefined);

    const pick = (nextVal?: string | null, prevVal?: string | null): string | undefined => {
      const cleaned = nextVal?.trim();
      return cleaned ? cleaned : prevVal?.trim() || undefined;
    };

    const portrait = portraitKey || prev?.portrait?.split('?')[0].trim() || primaryKey;
    const merged: UserSeed = {
      portrait,
      nick_name: pick(seed.nick_name, prev?.nick_name),
      user_name: pick(seed.user_name, prev?.user_name),
      avatar_url:
        pick(seed.avatar_url, prev?.avatar_url) ||
        (/^tb\.1\./i.test(portrait) ? portraitUrl(portrait) : undefined),
      ip_location: pick(seed.ip_location, prev?.ip_location),
      level: seed.level ?? prev?.level,
      is_bawu: seed.is_bawu ?? prev?.is_bawu,
      local_note: seed.local_note !== undefined ? seed.local_note : prev?.local_note,
    };

    this.userSeeds[primaryKey] = merged;
    if (portraitKey && portraitKey !== primaryKey) this.userSeeds[portraitKey] = merged;
    if (userNameKey && userNameKey !== primaryKey) this.userSeeds[userNameKey] = merged;
  }

  getUserSeed(id: string): UserSeed | null {
    const trimmed = id.trim();
    if (!trimmed) return null;
    const plain = trimmed.split('?')[0].trim();
    return this.userSeeds[plain] ?? this.userSeeds[trimmed] ?? null;
  }

  seedForum(seed: ForumSeed): void {
    if (!seed.fid) return;
    this.forumSeeds[seed.fid] = { ...this.forumSeeds[seed.fid], ...seed };
  }

  getForumSeed(fid: number): ForumSeed | null {
    return this.forumSeeds[fid] ?? null;
  }

  seedThread(thread: ThreadSummary): void {
    if (!thread.tid) return;
    this.threadSeeds[thread.tid] = thread;
    if (thread.author?.portrait) {
      this.seedUser({
        portrait: thread.author.portrait,
        nick_name: thread.author.nick_name,
        user_name: thread.author.user_name,
        avatar_url: thread.author.avatar_url,
        level: thread.author.level,
        ip_location: thread.author.ip_location,
        is_bawu: thread.author.is_bawu,
        local_note: thread.author.local_note,
      });
    }
  }

  getThreadSeed(tid: number): ThreadSummary | null {
    return this.threadSeeds[tid] ?? null;
  }

  setSearchForumScope(scope: { fid?: number; fname: string } | null): void {
    this.searchForumScope = scope
      ? { fid: scope.fid, fname: scope.fname.replace(/吧$/, '') }
      : null;
  }

  /** 为「添加贴吧」准备一次全新的贴吧搜索状态 */
  prepareForumSearch(): void {
    this.searchForumScope = null;
    this.searchQuery = '';
    this.searchInitialTab = 'forums';
    this.searchFocusNonce += 1;
  }

  /** 同一个服务断线重连：已有内容留在原地，悄悄换成新的 */
  refresh(): void {
    for (const resource of this.#all) if (resource.loaded || resource.error) void resource.load();
    void this.loadPatrolStatus();
    if (this.hasManagedForums) void this.refreshModerationReminders(false);
  }

  async loadPatrolStatus(force = false): Promise<void> {
    if (!force && this.patrolRaw !== null && this.#patrolStatusAt > 0 && Date.now() - this.#patrolStatusAt < 20_000) {
      return;
    }
    const epoch = this.#scopeEpoch;
    const scope = swrCache.scope;
    const mine = ++this.#patrolStatusSeq;
    try {
      const status = await api.patrolStatus();
      if (mine !== this.#patrolStatusSeq || epoch !== this.#scopeEpoch || swrCache.scope !== scope) return;
      this.patrolRaw = status;
      this.#patrolStatusAt = status ? Date.now() : 0;
      if (status) swrCache.setPatrolRaw(status, scope);
    } catch {
      // 状态拉取失败时不阻断主流程
    }
  }

  setPatrolStatus(status: PatrolStatus | null): void {
    this.patrolRaw = status;
    this.#patrolStatusAt = status ? Date.now() : 0;
    if (status) swrCache.setPatrolRaw(status, swrCache.scope);
  }

  setPatrolPaused(paused: boolean): void {
    if (this.patrolRaw) {
      this.patrolRaw = { ...this.patrolRaw, paused };
    } else {
      this.patrolRaw = { paused, circuit_breakers: {}, recent_runs: [] };
    }
    swrCache.setPatrolRaw(this.patrolRaw, swrCache.scope);
  }

  patrolGlobalLabel(): string {
    const status = this.patrolStatus;
    if (!status) return '自动巡检未开启（待命）';
    if (!status.running) return '全局巡检已暂停';
    const activeCount =
      status.active_patrol_forums ?? this.managed.filter((f) => f.patrol_enabled).length;
    return activeCount > 0 ? '全局巡检运行中' : '自动巡检未开启（待命）';
  }

  patrolForumLabel(forum: Pick<Forum, 'patrol_enabled'>): string {
    if (!forum.patrol_enabled) return '本吧未开启巡检';
    return this.patrolStatus?.running ? '巡检中' : '已配置（全局暂停）';
  }

  forum(fid: number): Forum | undefined {
    return this.forums.value.find((f) => f.fid === fid);
  }

  canManage(fid: number): boolean {
    return (this.forum(fid)?.bawu_role ?? 'none') !== 'none';
  }

  noteOf(author: Pick<AuthorBrief, 'portrait' | 'local_note'> | null | undefined): UserLocalNote | null {
    if (!author) return null;
    return this.notes[author.portrait] ?? author.local_note ?? null;
  }

  markThreadDeleted(tid: number): void {
    if (!tid || this.deletedTids.includes(tid)) return;
    this.deletedTids = [...this.deletedTids, tid].slice(-120);
  }

  syncWhitelistEntry(
    note: UserLocalNote,
    meta?: { name?: string; avatar_url?: string },
  ): void {
    const portrait = note.portrait.trim();
    if (!portrait) return;
    const prev = this.whitelist.find((item) => item.portrait === portrait);
    if (!note.is_whitelisted) {
      if (prev) {
        this.whitelist = this.whitelist.filter((item) => item.portrait !== portrait);
        saveScopedPref(swrCache.scope, WHITELIST_KEY, this.whitelist);
      }
      return;
    }
    const seed = this.getUserSeed(portrait);
    const entry: WhitelistEntry = {
      portrait,
      name: meta?.name?.trim() || prev?.name || seed?.nick_name || seed?.user_name || note.alias || portrait,
      avatar_url: meta?.avatar_url?.trim() || prev?.avatar_url || seed?.avatar_url || '',
      alias: note.alias,
      memo: note.memo,
      color: note.color,
      updated_at: Date.now(),
    };
    this.whitelist = [entry, ...this.whitelist.filter((item) => item.portrait !== portrait)];
    saveScopedPref(swrCache.scope, WHITELIST_KEY, this.whitelist);
  }

  async saveNote(
    note: UserLocalNote,
    meta?: { name?: string; avatar_url?: string },
  ): Promise<UserLocalNote> {
    const saved = await api.saveNote(note.portrait, note);
    this.notes[saved.portrait] = saved;
    this.syncWhitelistEntry(saved, meta);
    return saved;
  }

  async updateForum(fid: number, body: Parameters<typeof api.updateForum>[1]): Promise<void> {
    try {
      const saved = await api.updateForum(fid, body);
      this.forums.value = this.forums.value.map((f) => (f.fid === fid ? saved : f));
    } catch (error) {
      ui.toast(errorText(error), 'danger');
    }
  }
}

export const data = new DataStore();
