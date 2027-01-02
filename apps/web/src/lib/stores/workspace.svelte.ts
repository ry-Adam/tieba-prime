import { desktop, type DesktopRect, type DesktopWebTab } from '../desktop-bridge';
import { loadPref, loadScopedPref, savePref, saveScopedPref } from '../utils/storage';
import { ui } from './ui.svelte';
import { mobile, openExternal } from '../mobile-bridge';
import { forumTitle, newId } from '../utils/format';
import { forumTabKey, normalizeForumLookupName } from '../utils/forum-tab';
import { moved } from '../utils/reorder';

export type PageKey =
  | 'inbox'
  | 'rules'
  | 'rules_advanced'
  | 'batch'
  | 'settings'
  | 'messages'
  | 'search'
  | 'forums'
  | 'mine'
  | 'bookmarks'
  | 'history'
  | 'modhub';
export type ForumSection = 'feed' | 'blocks' | 'appeals' | 'keywords' | 'logs' | 'patrol' | 'more';
export type Side = 'left' | 'right';
/** 首页内的分页：推荐流、热点榜、进吧（进吧只在桌面端出现） */
export type HomeTab = 'recommend' | 'hot' | 'forums';

interface TabBase {
  id: string;
  title: string;
  /** 从哪个标签点开的，关闭后回到那里 */
  opener?: string;
  /** 临时标签：下一次点开帖子会复用它，双击标签可固定 */
  transient?: boolean;
}

export type Tab = TabBase &
  (
    | { kind: 'home' }
    | { kind: 'forum'; fid: number; fname?: string; avatar?: string; section: ForumSection; goodOnly?: boolean; goodJump?: number }
    | { kind: 'thread'; tid: number; fid?: number; fname?: string; pid?: number; cid?: number; floor?: number; seeLz?: boolean; jump?: number; accountId?: string; focusReplies?: boolean }
    | { kind: 'page'; page: PageKey }
    | { kind: 'topic'; topicName: string; topicId?: number; rank?: number; desc?: string; coverUrl?: string; discussNum?: number; heatScore?: number; tag?: string }
    | {
        kind: 'web';
        /** 桌面壳里真实网页的编号 */
        webId: string;
        /** 桌面壳确认网页已建好之前不参与布局 */
        ready: boolean;
        url: string;
        accountKey: string;
        loading: boolean;
        canGoBack: boolean;
        canGoForward: boolean;
      }
  );

export type WebTab = Extract<Tab, { kind: 'web' }>;
export type ThreadTab = Extract<Tab, { kind: 'thread' }>;
export type ForumTab = Extract<Tab, { kind: 'forum' }>;
export type TopicTab = Extract<Tab, { kind: 'topic' }>;

export const PAGE_TITLES: Record<PageKey, string> = {
  inbox: '待审箱',
  rules: '规则与巡检',
  rules_advanced: '高级编辑',
  batch: '批量与循封',
  settings: '设置',
  messages: '消息',
  search: '搜索',
  forums: '进吧',
  mine: '我的',
  bookmarks: '我的收藏',
  history: '浏览历史',
  modhub: '吧务工作台',
};

const VALID_PAGES = new Set<string>(Object.keys(PAGE_TITLES));
const MOBILE_ROOT_IDS = new Set(['home', 'page:forums', 'page:messages', 'page:mine']);

export type MobileRootKey = 'home' | 'forums' | 'messages' | 'mine';

const HOME: Tab = { id: 'home', kind: 'home', title: '首页' };

interface OpenOptions {
  background?: boolean;
  side?: Side;
}

const WORKSPACE_PREF = 'workspace';
const WORKSPACE_LEGACY_KEYS = ['tp.workspace'] as const;

type SavedWorkspace = { tabs?: unknown; left?: unknown; navStack?: unknown } | null;

function readSavedWorkspace(scope: string): SavedWorkspace {
  return loadScopedPref<SavedWorkspace>(scope, WORKSPACE_PREF, null, WORKSPACE_LEGACY_KEYS);
}

class Workspace {
  #scope = 'guest';
  tabs = $state<Tab[]>([HOME]);
  left = $state('home');
  right = $state<string | null>(null);
  side = $state<Side>('left');
  /** 移动端/子页真实来路返回栈，栈底始终为一级主标签（首页/进吧/消息/我的） */
  navStack = $state<string[]>(['home']);
  /** 分屏时左侧占比 */
  ratio = $state(loadPref('split.ratio', 0.5));
  homeTab = $state<HomeTab>('recommend');
  settingsSection = $state('accounts');
  batchSection = $state<'batch' | 'loop'>('batch');
  webRect = $state<DesktopRect | null>(null);
  /** 移动端吧头折叠态（仅在跨越滚动阈值时更新，避免滚动期高频重绘） */
  forumScrollMeta = $state<{ tabId: string; collapsed: boolean } | null>(null);
  forumScrollToTopTick = $state(0);
  /** 弹窗打开时桌面壳给的静态画面 */
  webSnapshot = $state<string | null>(null);

  isMobileRoot(id: string): boolean {
    return MOBILE_ROOT_IDS.has(id);
  }

  readonly activeId = $derived(this.side === 'right' && this.right ? this.right : this.left);
  readonly active = $derived(this.tabs.find((t) => t.id === this.activeId) ?? HOME);
  readonly inForumModeration = $derived(this.active.kind === 'forum' && Boolean(this.active.section) && this.active.section !== 'feed');
  readonly split = $derived(this.right !== null);
  readonly activeRootId = $derived.by(() => {
    if (this.isMobileRoot(this.activeId)) return this.activeId;
    const base = this.navStack[0];
    if (base && this.isMobileRoot(base)) return base;
    return this.#semanticRoot(this.active);
  });

  #semanticRoot(tab: Tab): string {
    if (tab.kind === 'page') {
      if (
        tab.page === 'settings' ||
        tab.page === 'rules' ||
        tab.page === 'rules_advanced' ||
        tab.page === 'batch' ||
        tab.page === 'inbox' ||
        tab.page === 'bookmarks' ||
        tab.page === 'history' ||
        tab.page === 'modhub'
      ) {
        return 'page:mine';
      }
      if (tab.page === 'forums') return 'page:forums';
      if (tab.page === 'messages') return 'page:messages';
      if (tab.page === 'mine') return 'page:mine';
    }
    if (tab.kind === 'forum') return 'page:forums';
    if (tab.kind === 'topic') return 'home';
    return 'home';
  }

  get mobileNavigation(): boolean {
    return ui.mobile || mobile.available || window.__tiebaPrimeNativeBack === true;
  }

  #ensureTabForId(id: string): boolean {
    if (this.find(id)) return true;
    if (id === 'home') return true;
    if (id.startsWith('page:')) {
      const page = id.slice(5) as PageKey;
      if (page in PAGE_TITLES) {
        this.tabs = [...this.tabs, { id, kind: 'page', page, title: PAGE_TITLES[page] }];
        return true;
      }
    }
    return false;
  }

  /** 标签仅负责缓存页面。即使复用已有标签，也要保留本次访问的上一页。 */
  #visit(id: string): void {
    if (this.isMobileRoot(id)) {
      this.navStack = [id];
      if (this.mobileNavigation) {
        this.tabs = this.tabs.filter((t) => t.kind !== 'thread' || !t.transient);
      }
      return;
    }
    const from = this.activeId;
    if (from === id) return;
    if (this.navStack.at(-1) !== from) {
      this.navStack = this.isMobileRoot(from) ? [from] : [this.#semanticRoot(this.active), from];
    }
    this.navStack.push(id);
    // 桌面标签可长期驻留，手机返回路径则保留到用户切换主导航。
    if (!this.mobileNavigation && this.navStack.length > 24) this.navStack.splice(1, 1);
  }

  /** 桌面壳同一时刻只能显示一个真实网页：优先当前焦点所在的一侧 */
  readonly liveWeb = $derived.by<WebTab | null>(() => {
    const other = this.activeId === this.left ? this.right : this.left;
    for (const id of [this.activeId, other]) {
      const tab = this.tabs.find((t) => t.id === id);
      if (tab?.kind === 'web' && tab.ready) return tab;
    }
    return null;
  });

  #restoreFromSaved(saved: SavedWorkspace): void {
    this.tabs = [HOME];
    this.left = 'home';
    this.right = null;
    this.side = 'left';
    this.navStack = ['home'];
    if (saved && typeof saved === 'object' && !Array.isArray(saved) && Array.isArray(saved.tabs) && saved.tabs.length) {
      const isValidTab = (raw: unknown): raw is Tab => {
        if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return false;
        const t = raw as Record<string, unknown>;
        if (typeof t.id !== 'string' || !t.id || typeof t.kind !== 'string' || typeof t.title !== 'string') {
          return false;
        }
        if (t.kind === 'web' || t.kind === 'home') return false;
        if (t.kind === 'page') return typeof t.page === 'string' && VALID_PAGES.has(t.page as PageKey);
        if (t.kind === 'forum') return typeof t.fid === 'number' && Number.isFinite(t.fid) && typeof t.fname === 'string';
        if (t.kind === 'thread') return typeof t.tid === 'number' && Number.isFinite(t.tid);
        return false;
      };
      const tabs = saved.tabs.filter(isValidTab);
      this.tabs = [HOME, ...tabs];
      const savedLeft = typeof saved.left === 'string' ? saved.left : 'home';
      this.left = this.tabs.some((t) => t.id === savedLeft) ? savedLeft : 'home';
      const activeTab = this.tabs.find((t) => t.id === this.left) ?? HOME;
      const path = Array.isArray(saved.navStack) ? saved.navStack.filter((x): x is string => typeof x === 'string') : null;
      if (
        path &&
        path.length > 0 &&
        this.isMobileRoot(path[0]) &&
        path.at(-1) === this.left &&
        path.slice(1).every((id) => !this.isMobileRoot(id) && this.find(id))
      ) {
        this.navStack = path;
      } else {
        this.navStack = this.isMobileRoot(this.left) ? [this.left] : [this.#semanticRoot(activeTab), this.left];
      }
    }
  }

  constructor() {
    this.#restoreFromSaved(readSavedWorkspace(this.#scope));
  }

  syncScope(scope: string): void {
    const next = (scope || 'guest').trim() || 'guest';
    if (next === this.#scope) return;
    const prev = this.#scope;
    this.#scope = next;
    const saved = readSavedWorkspace(next);
    const userAlreadyNavigatedDuringBoot =
      prev === 'guest' && (this.left !== 'home' || this.tabs.length > 1);
    const hasSavedTabs = Array.isArray(saved?.tabs) && saved.tabs.length > 0;
    if (userAlreadyNavigatedDuringBoot && !hasSavedTabs) {
      this.persist();
      return;
    }
    this.#restoreFromSaved(saved);
  }

  /** 网页标签依赖桌面壳，重启后不恢复；限制持久化数量防止 localStorage 无限膨胀 */
  persist(): void {
    const MAX_PERSIST_TABS = 24;
    const MAX_PERSIST_NAV_STACK = 30;
    const persistable = this.tabs.filter((t) => t.kind !== 'web').map((t) => $state.snapshot(t));
    const keepIds = new Set<string>(['home', this.left, ...(this.right ? [this.right] : [])]);
    let capped = persistable;
    if (persistable.length > MAX_PERSIST_TABS) {
      // eslint-disable-next-line svelte/prefer-svelte-reactivity -- local eviction Set inside persist()
      const evicted = new Set<string>();
      const excess = persistable.length - MAX_PERSIST_TABS;
      for (const t of persistable) {
        if (evicted.size >= excess) break;
        if (!keepIds.has(t.id)) evicted.add(t.id);
      }
      capped = persistable.filter((t) => !evicted.has(t.id));
    }
    const cappedNav =
      this.navStack.length > MAX_PERSIST_NAV_STACK
        ? [this.navStack[0], ...this.navStack.slice(-(MAX_PERSIST_NAV_STACK - 1))]
        : [...this.navStack];
    saveScopedPref(this.#scope, WORKSPACE_PREF, {
      tabs: capped,
      left: this.left,
      navStack: cappedNav,
    });
  }

  sideOf(id: string): Side | null {
    if (id === this.left) return 'left';
    return id === this.right ? 'right' : null;
  }

  find(id: string): Tab | undefined {
    return this.tabs.find((t) => t.id === id);
  }

  activate(id: string, side: Side = this.side): void {
    if (!this.find(id)) return;
    this.#visit(id);
    this.#show(id, side);
  }

  #show(id: string, side: Side = this.side): void {
    const shown = this.sideOf(id);
    if (shown) {
      this.side = shown;
      return;
    }
    if (side === 'right' && this.right !== null) this.right = id;
    else this.left = id;
  }

  #open(tab: Tab, options: OpenOptions = {}): void {
    const prevId = this.activeId;
    const existing = this.find(tab.id);
    if (existing) {
      if (!options.background) {
        if (prevId !== existing.id) existing.opener = prevId;
        this.activate(existing.id, options.side);
      }
      return;
    }
    tab.opener ??= prevId;
    const at = this.tabs.findIndex((t) => t.id === tab.opener);
    this.tabs = at < 0 ? [...this.tabs, tab] : this.tabs.toSpliced(at + 1, 0, tab);
    if (!options.background) {
      this.activate(tab.id, options.side);
    }
  }

  /** 底部一级主导航切换：直接进入目标一级页并重置子页返回栈 */
  switchRootTab(key: MobileRootKey): void {
    const id = key === 'home' ? 'home' : `page:${key}`;
    this.#ensureTabForId(id);
    this.activate(id);
  }

  openHome(section?: HomeTab): void {
    if (section) this.homeTab = section;
    this.activate('home');
  }

  setTabAvatar(tabId: string, avatar: string): void {
    const clean = avatar.trim();
    if (!clean) return;
    const tab = this.find(tabId);
    if (tab?.kind === 'forum' && tab.avatar !== clean) {
      tab.avatar = clean;
    }
  }

  setForumHeaderCollapsed(tabId: string, collapsed: boolean): void {
    const prev = this.forumScrollMeta;
    if (prev && prev.tabId === tabId && prev.collapsed === collapsed) return;
    this.forumScrollMeta = { tabId, collapsed };
  }

  requestForumScrollTop(): void {
    this.forumScrollToTopTick += 1;
  }

  openForum(fid: number, fname: string, section?: ForumSection, opts?: { goodOnly?: boolean }): void {
    const cleanFname = fname.trim();
    const title = cleanFname ? forumTitle(cleanFname) : '贴吧';
    const normFid = Number.isFinite(fid) && fid > 0 ? fid : 0;
    let id = forumTabKey(normFid, cleanFname);
    // 按吧名打开（fid=0）时，若已有同名已解析标签页则直接复用，避免重复标签
    if (normFid <= 0 && cleanFname) {
      const targetKey = normalizeForumLookupName(cleanFname);
      const existingByName = this.tabs.find(
        (t): t is ForumTab =>
          t.kind === 'forum' &&
          normalizeForumLookupName(t.fname ?? t.title ?? '') === targetKey,
      );
      if (existingByName) {
        id = existingByName.id;
      }
    }
    this.#open({
      id,
      kind: 'forum',
      fid: normFid,
      fname: cleanFname || undefined,
      title,
      section: section ?? 'feed',
      goodOnly: opts?.goodOnly,
    });
    const tab = this.find(id);
    if (tab?.kind === 'forum') {
      if (cleanFname) {
        tab.fname = cleanFname;
        tab.title = title;
      }
      tab.section = section ?? 'feed';
      if (opts?.goodOnly !== undefined) {
        tab.goodOnly = opts.goodOnly;
        tab.goodJump = (tab.goodJump ?? 0) + 1;
      }
    }
  }

  /** 当按吧名打开的临时标签页（forum:name:*）拿到真实 fid 后无缝升级为 forum:<fid> */
  resolveForumTabFid(tabId: string, fid: number, fname?: string): void {
    if (!Number.isFinite(fid) || fid <= 0) return;
    const idx = this.tabs.findIndex((t) => t.id === tabId);
    if (idx < 0) return;
    const tab = this.tabs[idx];
    if (tab.kind !== 'forum') return;
    const nextId = `forum:${fid}`;
    const cleanFname = fname?.trim();
    if (tab.id === nextId && tab.fid === fid) {
      if (cleanFname && !tab.fname) {
        tab.fname = cleanFname;
        tab.title = forumTitle(cleanFname);
      }
      return;
    }
    const existing = this.tabs.find((t) => t.id === nextId && t.id !== tabId);
    if (existing && existing.kind === 'forum') {
      if (cleanFname && !existing.fname) {
        existing.fname = cleanFname;
        existing.title = forumTitle(cleanFname);
      }
      if (tab.section && tab.section !== 'feed') existing.section = tab.section;
      if (tab.goodOnly !== undefined) existing.goodOnly = tab.goodOnly;
      this.tabs.splice(idx, 1);
      if (this.left === tabId) this.left = nextId;
      if (this.right === tabId) this.right = nextId;
      this.navStack = this.navStack.map((id) => (id === tabId ? nextId : id));
      this.persist();
      return;
    }
    tab.id = nextId;
    tab.fid = fid;
    if (cleanFname) {
      tab.fname = cleanFname;
      tab.title = forumTitle(cleanFname);
    }
    if (this.left === tabId) this.left = nextId;
    if (this.right === tabId) this.right = nextId;
    this.navStack = this.navStack.map((id) => (id === tabId ? nextId : id));
    this.persist();
  }

  /** 打开热点话题；同名话题只保留一个标签，再次打开时补全新拿到的榜单信息 */
  openHotTopic(topic: {
    name: string;
    topicId?: number;
    rank?: number;
    desc?: string;
    coverUrl?: string;
    discussNum?: number;
    heatScore?: number;
    tag?: string;
  }): void {
    const name = topic.name.trim();
    if (!name) return;
    const id = `topic:${name}`;
    const existing = this.find(id);
    if (existing?.kind === 'topic') {
      existing.topicId = topic.topicId || existing.topicId;
      existing.rank = topic.rank || existing.rank;
      existing.desc = topic.desc || existing.desc;
      existing.coverUrl = topic.coverUrl || existing.coverUrl;
      existing.discussNum = topic.discussNum || existing.discussNum;
      existing.heatScore = topic.heatScore || existing.heatScore;
      existing.tag = topic.tag || existing.tag;
    }
    this.#open({
      id,
      kind: 'topic',
      title: name,
      topicName: name,
      topicId: topic.topicId || undefined,
      rank: topic.rank || undefined,
      desc: topic.desc || undefined,
      coverUrl: topic.coverUrl || undefined,
      discussNum: topic.discussNum || undefined,
      heatScore: topic.heatScore || undefined,
      tag: topic.tag || undefined,
    });
  }

  openThread(
    target: { tid: number; fid?: number; pid?: number | null; cid?: number | null; floor?: number | null; seeLz?: boolean; title?: string; accountId?: string; /** 打开后直接定位到回复区 */ focusReplies?: boolean },
    options: OpenOptions = {},
  ): void {
    const prevId = this.activeId;
    const id = `thread:${target.tid}`;
    const existing = this.find(id);
    if (existing?.kind === 'thread') {
      const nextCid = target.cid && target.cid > 0 ? target.cid : undefined;
      const cidChanged = existing.cid !== nextCid;
      const seeLzChanged = target.seeLz !== undefined && existing.seeLz !== target.seeLz;
      existing.cid = nextCid;
      if (target.seeLz !== undefined) existing.seeLz = target.seeLz;
      if (target.accountId) existing.accountId = target.accountId;
      if (target.focusReplies) existing.focusReplies = true;
      if (target.fid && !existing.fid) existing.fid = target.fid;
      if (target.title && (!existing.title || existing.title === '帖子')) existing.title = target.title;
      if (target.pid || cidChanged || seeLzChanged) {
        if (target.pid) {
          existing.pid = target.pid;
          existing.floor = target.floor ?? undefined;
        }
        existing.jump = (existing.jump ?? 0) + 1;
      }
      if (!options.background) {
        if (prevId !== id) existing.opener = prevId;
        this.activate(id);
      }
      return;
    }
    const nextCid = target.cid && target.cid > 0 ? target.cid : undefined;
    const tab: ThreadTab = {
      id,
      kind: 'thread',
      tid: target.tid,
      fid: target.fid,
      pid: target.pid ?? undefined,
      cid: nextCid,
      floor: target.floor ?? undefined,
      seeLz: target.seeLz,
      accountId: target.accountId,
      title: target.title || '帖子',
      focusReplies: target.focusReplies,
      opener: prevId,
      transient: !options.background,
    };
    // 分屏时，从左边的列表点帖子在右边看，反之亦然
    const source = this.active;
    const side: Side =
      this.split && source.kind !== 'thread' ? (this.side === 'left' ? 'right' : 'left') : this.side;
    if (tab.transient && !this.mobileNavigation) {
      const at = this.tabs.findIndex((t) => t.kind === 'thread' && t.transient);
      if (at >= 0) {
        const old = this.tabs[at];
        tab.opener = old.id === prevId ? old.opener : prevId;
        const shown = this.sideOf(old.id);
        this.#visit(id);
        this.tabs = this.tabs.with(at, tab);
        if (shown === 'left') this.left = id;
        if (shown === 'right') this.right = id;
        if (shown) this.side = shown;
        else this.#show(id, side);
        return;
      }
    }
    this.#open(tab, { ...options, side });
  }

  /** 保留当前页，在另一侧打开帖子 */
  openBeside(target: { tid: number; fid?: number; title?: string }): void {
    this.openThread(target, { background: true });
    const id = `thread:${target.tid}`;
    if (this.sideOf(id)) return;
    if (this.right === null) this.right = id;
    else if (this.side === 'left') this.right = id;
    else this.left = id;
    this.side = this.sideOf(id) ?? this.side;
  }

  openPage(page: PageKey): void {
    this.#open({ id: `page:${page}`, kind: 'page', page, title: PAGE_TITLES[page] });
  }

  openSettings(section: string): void {
    this.settingsSection = section;
    this.openPage('settings');
  }

  /** 桌面端开内嵌网页；网页端和手机端交给系统浏览器 */
  openWeb(url: string, accountKey = 'default', title = '网页'): void {
    if (!desktop.available) {
      openExternal(url);
      return;
    }
    const webId = newId();
    this.#open({
      id: `web:${webId}`,
      kind: 'web',
      webId,
      ready: false,
      url,
      accountKey,
      title,
      loading: true,
      canGoBack: false,
      canGoForward: false,
    });
    desktop
      .openWebTab({ tabId: webId, url, accountKey, activate: false })
      .then((info) => info && this.syncWeb(info, webId))
      .catch(() => {
        const tab = this.#web(webId);
        if (tab) Object.assign(tab, { loading: false, title: '网页打开失败' });
      });
  }

  #web(webId: string): WebTab | undefined {
    return this.tabs.find((t): t is WebTab => t.kind === 'web' && t.webId === webId);
  }

  /** 桌面壳推来的网页状态。不认识的编号（如登录页、网页里点开的新窗口）收编成新标签。 */
  syncWeb(info: DesktopWebTab, requestedId = info.id): void {
    const state = {
      webId: info.id,
      ready: true,
      url: info.url,
      accountKey: info.accountKey,
      title: info.title || (info.isLoginTab ? '登录贴吧' : '网页'),
      loading: info.isLoading,
      canGoBack: info.canGoBack,
      canGoForward: info.canGoForward,
    };
    const tab = this.#web(requestedId) ?? this.#web(info.id);
    if (tab) Object.assign(tab, state);
    else this.#open({ id: `web:${info.id}`, kind: 'web', ...state });
  }

  dropWeb(webId: string): void {
    const tab = this.#web(webId);
    if (tab) this.close(tab.id);
  }

  pin(id: string): void {
    const tab = this.find(id);
    if (tab) tab.transient = false;
  }

  setThreadForum(id: string, fid: number, fname: string): void {
    const tab = this.find(id);
    if (!tab || tab.kind !== 'thread') return;
    if (fid > 0 && tab.fid !== fid) tab.fid = fid;
    if (fname && tab.fname !== fname) tab.fname = fname;
  }

  close(id: string): void {
    const at = this.tabs.findIndex((t) => t.id === id);
    const tab = this.tabs[at];
    if (!tab || tab.kind === 'home') return;
    if (this.mobileNavigation && id === this.activeId) {
      // 显式关闭会移除同一标签的全部访问记录，不能在下一次返回时复活它。
      this.navStack = [...this.navStack.slice(0, -1).filter((entry) => entry !== id), id];
      this.popMobileBack();
      if (!this.find(id)) return;
    }
    this.navStack = this.navStack.filter((entry) => entry !== id);
    const side = this.sideOf(id);
    this.tabs = this.tabs.filter((t) => t.id !== id);
    if (side) {
      const taken = side === 'left' ? this.right : this.left;
      const candidates = [tab.opener, 'home'];
      const next = candidates.find((c) => c && c !== taken && this.find(c));
      if (side === 'right') {
        this.right = next ?? null;
        if (!next) this.side = 'left';
      } else if (next) {
        this.left = next;
      } else {
        // 只剩另一侧的标签可用，收起分屏
        this.left = this.right ?? 'home';
        this.right = null;
        this.side = 'left';
      }
    }
    if (tab.kind === 'web') desktop.closeWebTab(tab.webId);
  }

  /** 拖拽排序；「逛贴」固定在最前 */
  moveTab(from: number, to: number): void {
    if (from < 1 || to < 1 || to >= this.tabs.length) return;
    this.tabs = moved(this.tabs, from, to);
  }

  /** 换了服务器或退出登录：旧页面全部关掉 */
  reset(): void {
    for (const tab of this.tabs) if (tab.kind === 'web') desktop.closeWebTab(tab.webId);
    this.navStack = ['home'];
    this.tabs = [HOME];
    this.left = 'home';
    this.right = null;
    this.side = 'left';
    this.homeTab = 'recommend';
    this.webRect = null;
    this.webSnapshot = null;
    this.persist();
  }

  closeOthers(id: string): void {
    for (const tab of this.tabs.slice()) if (tab.id !== id) this.close(tab.id);
    if (this.find(id)) this.activate(id);
  }

  /** 把标签放到另一侧；没有分屏时顺便打开分屏 */
  sendToOtherSide(id: string): void {
    if (this.right === null) {
      if (id === this.left) {
        const tab = this.find(id);
        const next = [tab?.opener, 'home', ...this.tabs.map((t) => t.id)].find(
          (c) => c && c !== id && this.find(c),
        );
        if (!next) return;
        this.left = next;
      }
      this.right = id;
      this.side = 'right';
      return;
    }
    if (this.sideOf(id)) {
      [this.left, this.right] = [this.right, this.left];
      this.side = this.sideOf(id) ?? 'left';
    } else {
      this.activate(id, this.side === 'left' ? 'right' : 'left');
    }
  }

  toggleSplit(): void {
    if (this.right === null) {
      this.sendToOtherSide(this.activeId);
      return;
    }
    this.left = this.activeId;
    this.right = null;
    this.side = 'left';
  }

  unsplit(): void {
    if (this.right !== null) this.toggleSplit();
  }

  setRatio(value: number): void {
    this.ratio = Math.min(0.72, Math.max(0.28, value));
    savePref('split.ratio', this.ratio);
  }

  /** 退回上次访问的页面。切换过底栏后，根页只返回首页。 */
  popMobileBack(): boolean {
    const current = this.active;
    if (current.id === 'home') return false;
    if (this.isMobileRoot(current.id)) {
      this.switchRootTab('home');
      return true;
    }

    const path = this.navStack.at(-1) === current.id ? this.navStack.slice(0, -1) : [];
    while (path.length && (path.at(-1) === current.id || !this.#ensureTabForId(path.at(-1)!))) {
      path.pop();
    }
    if (!path.length) {
      const root = this.#semanticRoot(current);
      this.#ensureTabForId(root);
      path.push(root);
    }
    this.navStack = path;
    this.#show(path.at(-1)!);

    if (!path.includes(current.id) && (current.kind === 'web' || current.transient)) {
      if (current.kind === 'web') desktop.closeWebTab(current.webId);
      this.tabs = this.tabs.filter((t) => t.id !== current.id);
      if (this.right === current.id) this.right = null;
    }
    return true;
  }

  returnToForumFeed(tab: ForumTab): void {
    tab.section = 'feed';
  }

  back(): boolean {
    if (ui.dismissTop()) return true;
    const current = this.active;
    if (current.kind === 'forum' && this.inForumModeration) {
      this.returnToForumFeed(current);
      return true;
    }
    return this.popMobileBack();
  }
}

export const workspace = new Workspace();
