import { desktop } from '../desktop-bridge';
import type { AccountRole, JsonValue, RuleScope, ThreadDetail } from '../types';
import type { IconType } from '../utils/icon';
import { loadPref, savePref } from '../utils/storage';

import { mobile } from '../mobile-bridge';

export type Theme = 'light' | 'dark' | 'system';

function readStoredTheme(): Theme {
  try {
    const saved = localStorage.getItem('tp.theme');
    if (saved === 'light' || saved === 'dark' || saved === 'system') return saved;
  } catch {
    // 忽略存储不可用
  }
  return 'system';
}

function systemPrefersDark(): boolean {
  return window.matchMedia?.('(prefers-color-scheme: dark)').matches ?? false;
}
function readStoredSidebarMode(): 'hidden' | 'pinned' {
  try {
    const saved = localStorage.getItem('sidebar.mode');
    if (saved === 'pinned' || saved === 'hidden') return saved;
  } catch {
    // 忽略存储不可用
  }
  return 'hidden';
}

export type LoginTab = 'qr' | 'web' | 'manual';

export interface RulesAdvancedFocus {
  scope?: RuleScope;
  section?: 'presets' | 'lore' | 'cleaners' | 'test';
  presetId?: string;
  packId?: string;
  fid?: number;
}

export interface LoginDialogState {
  tab?: LoginTab;
  role?: AccountRole;
  label?: string;
  isDefault?: boolean;
  title?: string;
}

export interface Toast {
  id: number;
  tone: 'info' | 'success' | 'danger';
  text: string;
  action?: { label: string; run: () => void };
}

export interface AskOptions {
  title: string;
  body?: string;
  okLabel: string;
  danger?: boolean;
  /** 额外勾选项，返回时带上勾选状态 */
  option?: { label: string; checked: boolean };
  /** 额外文本输入（如可选的删帖理由），返回时带上输入值；presets 提供一键快选理由 */
  input?: { label?: string; placeholder?: string; value?: string; maxLength?: number; presets?: readonly string[] };
}

export interface MenuItem {
  label: string;
  icon?: IconType;
  hint?: string;
  /** 用头像代替图标 */
  avatar?: { src: string; name: string };
  checked?: boolean;
  danger?: boolean;
  disabled?: boolean;
  separated?: boolean;
  run: () => void;
}

export interface InspectTarget {
  fid: number;
  fname: string;
  content_type: 'thread' | 'post' | 'comment';
  title: string;
  content: string;
  author_name: string;
  author_level: number;
  author_ip: string;
  user_tags: string[];
  has_images: boolean;
  is_protected_user?: boolean;
}

export interface ActiveProfileContext {
  query: string;
  portrait: string;
  user_id?: number;
  user_name?: string;
  nick_name?: string;
  display_name: string;
  tb_age?: string;
  ip_location?: string;
  is_self: boolean;
}

export interface DeleteTarget {
  fid: number;
  tid: number;
  pid: number | null;
  title: string;
  authorName: string;
  portrait: string;
  isThreadAuthor: boolean;
  /** 打开弹窗时预选的操作 */
  withBlock: boolean;
  cascade: boolean;
  onDone?: () => void;
}

export interface ExternalUrlRequest {
  token: string;
  url: string;
  host: string;
  tabId?: string;
  accountKey?: string;
}

let toastSeq = 0;

function detectTouchDevice(): boolean {
  if (typeof window === 'undefined') return false;
  if (typeof navigator !== 'undefined') {
    if (navigator.maxTouchPoints > 0) return true;
    if (/Android|iPhone|iPad|iPod|Mobile/i.test(navigator.userAgent || '')) return true;
  }
  if (typeof window.matchMedia === 'function') {
    if (
      window.matchMedia('(pointer: coarse)').matches ||
      window.matchMedia('(any-pointer: coarse)').matches
    ) {
      return true;
    }
  }
  return false;
}

class UiStore {
  theme = $state<Theme>(readStoredTheme());
  #systemDark = $state(systemPrefersDark());
  readonly resolvedTheme = $derived<'light' | 'dark'>(
    this.theme === 'system' ? (this.#systemDark ? 'dark' : 'light') : this.theme,
  );
  width = $state(window.innerWidth);
  height = $state(window.innerHeight);
  viewportHeight = $state(window.visualViewport?.height ?? window.innerHeight);
  vvTop = $state(window.visualViewport?.offsetTop ?? 0);
  touchDevice = $state(detectTouchDevice());
  readonly imeInset = $derived(Math.max(0, Math.round(this.height - this.viewportHeight)));
  readonly imeOpen = $derived(this.imeInset > 120);
  readonly shortViewport = $derived(this.viewportHeight <= 480);
  readonly mobile = $derived(this.width < 768 || (this.touchDevice && this.height <= 540));
  readonly compactMobile = $derived(this.mobile || (this.viewportHeight <= 500 && this.width < 960));
  /** 够宽时右侧抽屉与工作区并排，否则浮在上层 */
  readonly dockDrawer = $derived(this.width >= 1240);

  syncViewport(): void {
    if (typeof window === 'undefined') return;
    const iw = window.innerWidth;
    const ih = window.innerHeight;
    const vv = window.visualViewport;
    const vvh = vv ? vv.height : ih;
    const vvTop = vv ? vv.offsetTop : 0;
    const vvBottom = Math.max(0, ih - vvTop - vvh);
    const imeInset = Math.max(0, Math.round(ih - vvh));
    if (this.width !== iw) this.width = iw;
    if (this.height !== ih) this.height = ih;
    if (this.viewportHeight !== vvh) this.viewportHeight = vvh;
    if (this.vvTop !== vvTop) this.vvTop = vvTop;
    const touch = detectTouchDevice();
    if (this.touchDevice !== touch) this.touchDevice = touch;
    const root = document.documentElement;
    if (imeInset > 0) {
      const vvhStr = `${Math.round(vvh)}px`;
      const topStr = `${Math.round(vvTop)}px`;
      const btmStr = `${Math.round(vvBottom)}px`;
      const imeStr = `${imeInset}px`;
      if (root.dataset.imeVv !== 'true') root.dataset.imeVv = 'true';
      if (root.style.getPropertyValue('--vvh') !== vvhStr) root.style.setProperty('--vvh', vvhStr);
      if (root.style.getPropertyValue('--vv-top') !== topStr) root.style.setProperty('--vv-top', topStr);
      if (root.style.getPropertyValue('--vv-bottom') !== btmStr) root.style.setProperty('--vv-bottom', btmStr);
      if (root.style.getPropertyValue('--ime-height') !== imeStr) root.style.setProperty('--ime-height', imeStr);
    } else if (root.dataset.imeVv === 'true' || root.style.getPropertyValue('--ime-height') !== '0px') {
      delete root.dataset.imeVv;
      root.style.setProperty('--vvh', '100dvh');
      root.style.setProperty('--vv-top', '0px');
      root.style.setProperty('--vv-bottom', '0px');
      root.style.setProperty('--ime-height', '0px');
    }
  }

  toasts = $state<Toast[]>([]);
  #toastTimers = new Map<number, ReturnType<typeof setTimeout>>();
  asking = $state<(AskOptions & { resolve: (r: { ok: boolean; option: boolean; text?: string }) => void }) | null>(null);
  externalUrlRequest = $state<ExternalUrlRequest | null>(null);

  paletteOpen = $state(false);
  #assistantOpen = $state(false);
  /** 从别处带进助手的提问 */
  assistantDraft = $state('');
  /** 随提问附带的资料。昵称、发言等外部内容只能放这里，不能拼进提问里 */
  assistantMaterial = $state<JsonValue | null>(null);
  /** 打开助手后默认切换的子视图 */
  assistantInitialView = $state<'chat' | 'history' | 'memory' | 'rp' | null>(null);
  assistantRpTarget = $state<{ tab: 'characters' | 'lore'; characterId?: string; packId?: string } | null>(null);

  openAssistantRp(target: NonNullable<UiStore['assistantRpTarget']>): void {
    this.assistantRpTarget = target;
    this.assistantInitialView = 'rp';
    this.assistantOpen = true;
  }

  #profileQuery = $state<string | null>(null);
  profileBasicInfoOpen = $state(false);
  profileFocusBan = $state(false);
  profileInitialTab = $state<'posts' | 'forums' | 'follows' | 'fans' | 'analysis' | 'note' | 'mod' | null>(null);
  /** 当前打开中的个人资料页实时上下文（供 AI 助手实时锚定当前正在查看的用户） */
  activeProfile = $state<ActiveProfileContext | null>(null);
  fullscreenElement = $state.raw<Element | null>(null);
  lightbox = $state<{ images: string[]; thumbs?: string[]; index: number } | null>(null);
  deleting = $state<DeleteTarget | null>(null);
  sweeping = $state<ThreadDetail | null>(null);
  bindingForum = $state<{ fname: string } | null>(null);
  bumpTarget = $state<{
    fid: number;
    fname: string;
    tid: number;
    thread_title: string;
    account_id?: string | null;
  } | null>(null);
  loginDialog = $state<LoginDialogState | null>(null);
  inspectTarget = $state<InspectTarget | null>(null);
  rulesScope = $state<RuleScope | null>(null);
  rulesForumFid = $state<number | null>(null);
  rulesAdvancedFocus = $state<RulesAdvancedFocus | null>(null);
  sidebarMode = $state<'hidden' | 'pinned'>(readStoredSidebarMode());
  sidebarDrawerOpen = $state(false);
  /** 宽屏下用户选择固定时并排停靠，窄屏自动降级为隐藏/抽屉以免挤压阅读区 */
  readonly sidebarPinnedActive = $derived(!this.mobile && this.sidebarMode === 'pinned' && this.width >= 1360);
  readonly sidebarVisible = $derived(this.sidebarPinnedActive || this.sidebarDrawerOpen);
  readonly sidebarCollapsed = $derived(!this.sidebarPinnedActive);
  hideModTools = $state(loadPref('nav.simple', false));
  /** 剪贴板贴吧链接提示：移动端默认开启，桌面端默认关闭 */
  clipboardLinkSniff = $state(
    loadPref('ui.clipboardLinkSniff', mobile.available || (typeof window !== 'undefined' && window.innerWidth < 768)),
  );
  /** 从封禁名单带到循封页的对象 */
  loopDraft = $state<{ fid: number; portrait: string; name: string; userName?: string; userId?: number } | null>(null);

  readonly drawerOpen = $derived(this.#profileQuery !== null || this.#assistantOpen);

  #dismissSeq = 0;
  #profileSeq = 0;
  #assistantSeq = 0;
  #layers: Array<{ id: string; close: () => void; seq: number }> = [];
  layerCount = $state(0);
  topLayerId = $state<string | null>(null);

  get assistantOpen(): boolean {
    return this.#assistantOpen;
  }

  set assistantOpen(open: boolean) {
    if (open && !this.#assistantOpen) this.#assistantSeq = ++this.#dismissSeq;
    else if (!open) this.#assistantSeq = 0;
    this.#assistantOpen = open;
  }

  get profileQuery(): string | null {
    return this.#profileQuery;
  }

  set profileQuery(query: string | null) {
    if (query !== null && this.#profileQuery === null) this.#profileSeq = ++this.#dismissSeq;
    else if (query === null) this.#profileSeq = 0;
    this.#profileQuery = query;
  }
  // 异步加载弹窗期间也要拦住返回，避免先退掉下面的页面。
  readonly canDismiss = $derived(Boolean(
    this.fullscreenElement || this.lightbox || this.profileBasicInfoOpen || this.layerCount || this.asking || this.paletteOpen || this.deleting ||
    this.sweeping || this.bindingForum || this.bumpTarget || this.loginDialog || this.inspectTarget ||
    this.externalUrlRequest || this.sidebarDrawerOpen || this.drawerOpen
  ));

  #syncLayers(): void {
    this.layerCount = this.#layers.length;
    this.topLayerId = this.#layers.at(-1)?.id ?? null;
  }

  constructor() {
    const media = window.matchMedia?.('(prefers-color-scheme: dark)');
    if (media) {
      const update = () => {
        this.#systemDark = media.matches;
        if (this.theme === 'system') {
          document.documentElement.dataset.theme = media.matches ? 'dark' : 'light';
          void mobile.setSystemBarsTheme('system');
        }
      };
      media.addEventListener?.('change', update);
    }
    void mobile.setSystemBarsTheme(this.theme);
  }

  setTheme(theme: Theme): void {
    this.theme = theme;
    const resolved = theme === 'system' ? (systemPrefersDark() ? 'dark' : 'light') : theme;
    document.documentElement.dataset.theme = resolved;
    void mobile.setSystemBarsTheme(theme);
    try {
      localStorage.setItem('tp.theme', theme);
    } catch {
      // 只在本次会话生效
    }
  }

  openSidebarDrawer(): void {
    this.sidebarDrawerOpen = true;
  }

  closeSidebarDrawer(): void {
    this.sidebarDrawerOpen = false;
  }

  pinSidebar(): void {
    this.sidebarMode = 'pinned';
    this.sidebarDrawerOpen = false;
    try {
      localStorage.setItem('sidebar.mode', 'pinned');
    } catch {
      // 忽略存储不可用
    }
  }

  unpinSidebar(): void {
    this.sidebarMode = 'hidden';
    this.sidebarDrawerOpen = false;
    try {
      localStorage.setItem('sidebar.mode', 'hidden');
    } catch {
      // 忽略存储不可用
    }
  }

  toggleSidebar(): void {
    if (this.sidebarPinnedActive) {
      this.unpinSidebar();
    } else {
      this.sidebarDrawerOpen = !this.sidebarDrawerOpen;
    }
  }

  setHideModTools(hide: boolean): void {
    this.hideModTools = hide;
    savePref('nav.simple', hide);
  }

  setClipboardLinkSniff(enabled: boolean): void {
    this.clipboardLinkSniff = enabled;
    savePref('ui.clipboardLinkSniff', enabled);
  }

  openLogin(options: LoginDialogState = {}): void {
    this.loginDialog = { ...options };
  }

  toast(text: string, tone: Toast['tone'] = 'info', action?: Toast['action']): void {
    if (!text) return;
    // 同一句话还在屏幕上时只续时，不叠第二条
    const same = this.toasts.find((t) => t.tone === tone && t.text === text);
    const id = same?.id ?? ++toastSeq;
    if (same) {
      same.action = action;
    } else {
      for (const old of this.toasts.slice(0, -3)) this.#clearToastTimer(old.id);
      this.toasts = [...this.toasts.slice(-3), { id, tone, text, action }];
    }
    this.#clearToastTimer(id);
    this.#toastTimers.set(
      id,
      setTimeout(() => this.dropToast(id), action || tone === 'danger' ? 7000 : 3500),
    );
  }

  #clearToastTimer(id: number): void {
    clearTimeout(this.#toastTimers.get(id));
    this.#toastTimers.delete(id);
  }

  dropToast(id: number): void {
    this.#clearToastTimer(id);
    this.toasts = this.toasts.filter((t) => t.id !== id);
  }

  ask(options: AskOptions): Promise<{ ok: boolean; option: boolean; text?: string }> {
    this.asking?.resolve({ ok: false, option: false });
    return new Promise((resolve) => {
      this.asking = { ...options, resolve };
    });
  }

  answer(ok: boolean, option = false, text?: string): void {
    this.asking?.resolve({ ok, option, text });
    this.asking = null;
  }

  openProfile(
    query: string,
    focusBanOrOpts:
      | boolean
      | {
          focusBan?: boolean;
          initialTab?: 'posts' | 'forums' | 'follows' | 'fans' | 'analysis' | 'note' | 'mod';
        } = false,
  ): void {
    const opts = typeof focusBanOrOpts === 'boolean' ? { focusBan: focusBanOrOpts } : focusBanOrOpts;
    const wasHidden = this.#profileQuery === null || this.#assistantOpen;
    this.profileFocusBan = Boolean(opts.focusBan || opts.initialTab === 'mod');
    this.profileInitialTab = opts.initialTab ?? (opts.focusBan ? 'mod' : null);
    this.profileBasicInfoOpen = false;
    this.assistantOpen = false;
    // 切换用户时立即覆盖实时档案上下文，避免异步加载前残留上一位用户的资料
    const trimmed = query.trim();
    this.activeProfile = trimmed
      ? {
          query: trimmed,
          portrait: trimmed.startsWith('tb.') ? trimmed : '',
          display_name: trimmed,
          is_self: false,
        }
      : null;
    this.profileQuery = query;
    if (wasHidden) this.#profileSeq = ++this.#dismissSeq;
  }

  askAssistant(question: string, material: JsonValue | null = null): void {
    this.assistantMaterial = material;
    this.assistantDraft = question;
    this.assistantOpen = true;
  }

  /** 会话结束：所有弹层和操作框都指向旧服务，一律关掉 */
  endSession(): void {
    this.answer(false);
    this.paletteOpen = false;
    this.assistantOpen = false;
    this.assistantDraft = '';
    this.assistantMaterial = null;
    this.profileQuery = null;
    this.profileBasicInfoOpen = false;
    this.activeProfile = null;
    this.lightbox = null;
    this.deleting = null;
    this.sweeping = null;
    this.bindingForum = null;
    this.bumpTarget = null;
    this.loginDialog = null;
    this.inspectTarget = null;
    this.rulesScope = null;
    this.loopDraft = null;
    this.sidebarDrawerOpen = false;
    for (const t of this.toasts) this.#clearToastTimer(t.id);
    this.toasts = [];
  }

  closeDrawer(): void {
    if (this.assistantOpen) {
      this.assistantOpen = false;
    } else if (this.profileQuery !== null) {
      this.profileQuery = null;
      this.profileBasicInfoOpen = false;
      this.profileFocusBan = false;
      this.profileInitialTab = null;
      this.activeProfile = null;
    }
  }

  /**
   * 深链/通知/正文链接等外部跳转前收起浮层抽屉：
   * 手机端档案与助手是整屏抽屉（z-[60]），不收起会把刚打开的帖子压在下面，
   * 用户看到的还是原页面，以为跳转失败。宽屏停靠模式下抽屉与工作区并排，保留。
   */
  dismissForNavigation(): void {
    if (this.dockDrawer) return;
    while (this.drawerOpen) this.closeDrawer();
    if (this.sidebarDrawerOpen) this.closeSidebarDrawer();
  }

  /** 弹层登记：桌面内嵌网页据此让位，手机返回键据此逐层关闭 */
  pushLayer(id: string, close: () => void): () => void {
    const seq = ++this.#dismissSeq;
    this.#layers = [...this.#layers.filter((l) => l.id !== id), { id, close, seq }];
    this.#syncLayers();
    desktop.setModal(id, true);
    return () => {
      this.#layers = this.#layers.filter((l) => l.id !== id);
      this.#syncLayers();
      desktop.setModal(id, false);
    };
  }

  get hasLayer(): boolean {
    return this.#layers.length > 0;
  }

  #topDrawerSeq(): number {
    if (this.#assistantOpen) return this.#assistantSeq;
    if (this.#profileQuery !== null) return this.#profileSeq;
    return 0;
  }

  /** 当前右侧抽屉（助手/档案）是否严格叠在所有已登记子层之上 */
  get drawerOnTop(): boolean {
    const drawerSeq = this.#topDrawerSeq();
    if (drawerSeq === 0) return false;
    const topLayerSeq = this.#layers.at(-1)?.seq ?? 0;
    return drawerSeq > topLayerSeq;
  }

  closeTopLayer(): boolean {
    const top = this.#layers.at(-1);
    if (!top) return false;
    top.close();
    return true;
  }

  dismissTop(): boolean {
    if (this.fullscreenElement) {
      void document.exitFullscreen().catch(() => {});
      return true;
    }
    if (this.lightbox) this.lightbox = null;
    else if (this.asking) this.answer(false);
    else if (this.profileBasicInfoOpen) this.profileBasicInfoOpen = false;
    else if (!this.drawerOnTop && this.closeTopLayer()) return true;
    // 已挂载的弹窗必须走自身的关闭回调（包括提交期间的锁定）；
    // 仍在懒加载中的顶层弹窗优先于抽屉与底层子视图关闭。
    else if (this.paletteOpen) this.paletteOpen = false;
    else if (this.externalUrlRequest) this.externalUrlRequest = null;
    else if (this.inspectTarget) this.inspectTarget = null;
    else if (this.loginDialog) this.loginDialog = null;
    else if (this.bumpTarget) this.bumpTarget = null;
    else if (this.bindingForum) this.bindingForum = null;
    else if (this.sweeping) this.sweeping = null;
    else if (this.deleting) this.deleting = null;
    else if (this.drawerOpen) this.closeDrawer();
    else if (this.closeTopLayer()) return true;
    else if (this.sidebarDrawerOpen) this.closeSidebarDrawer();
    else return false;
    return true;
  }
}

export const ui = new UiStore();
