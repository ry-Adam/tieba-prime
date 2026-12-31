import type {
  ContentRect,
  ViewportComputedState,
  ViewportLayoutInput,
} from '../shared/types';

export interface WindowSize {
  width: number;
  height: number;
}

export interface ManagedViewportView {
  readonly id: string;
  setBounds(rect: ContentRect): void;
  setVisible(visible: boolean): void;
  captureSnapshot(): Promise<string | null>;
  destroy(): void;
}

export interface ViewHostAdapter {
  attach(view: ManagedViewportView): void;
  detach(view: ManagedViewportView): void;
  getWindowSize(): WindowSize;
}

export interface ModalSnapshotEvent {
  tabId: string | null;
  dataUrl: string | null;
  modalCount: number;
}

export interface ViewportCoordinatorOptions {
  host: ViewHostAdapter;
  onSnapshotChange?: (event: ModalSnapshotEvent) => void;
  onActiveTabChange?: (tabId: string | null) => void;
  snapshotTimeoutMs?: number;
}

const DEFAULT_SNAPSHOT_TIMEOUT_MS = 250;

export function sanitizeRect(rect: Partial<ContentRect>, fallback: ContentRect): ContentRect {
  const x = Number.isFinite(rect.x) ? Math.max(0, Math.round(rect.x as number)) : fallback.x;
  const y = Number.isFinite(rect.y) ? Math.max(0, Math.round(rect.y as number)) : fallback.y;
  const width = Number.isFinite(rect.width)
    ? Math.max(0, Math.round(rect.width as number))
    : fallback.width;
  const height = Number.isFinite(rect.height)
    ? Math.max(0, Math.round(rect.height as number))
    : fallback.height;
  return { x, y, width, height };
}

export function computeEffectiveRect(
  contentRect: ContentRect,
  rightDrawerWidth: number,
  windowSize: WindowSize,
): ContentRect {
  const maxWidth = Math.max(0, Math.floor(windowSize.width));
  const maxHeight = Math.max(0, Math.floor(windowSize.height));

  const x = Math.min(Math.max(0, Math.round(contentRect.x)), maxWidth);
  const y = Math.min(Math.max(0, Math.round(contentRect.y)), maxHeight);

  const clampedDrawer = Math.max(0, Math.round(rightDrawerWidth));
  const availWidth = Math.max(0, maxWidth - x);
  const availHeight = Math.max(0, maxHeight - y);

  const rawWidth = Math.min(Math.max(0, Math.round(contentRect.width)), availWidth);
  const width = Math.max(0, rawWidth - clampedDrawer);
  const height = Math.min(Math.max(0, Math.round(contentRect.height)), availHeight);

  return { x, y, width, height };
}

async function captureWithTimeout(
  view: ManagedViewportView,
  timeoutMs: number,
): Promise<string | null> {
  let timer: NodeJS.Timeout | undefined;
  try {
    const result = await Promise.race<string | null>([
      view.captureSnapshot().catch(() => null),
      new Promise<null>((resolve) => {
        timer = setTimeout(() => resolve(null), timeoutMs);
      }),
    ]);
    return result;
  } finally {
    if (timer) clearTimeout(timer);
  }
}

/**
 * 确定性内嵌网页视口协同状态机：
 * - 侧栏或助手抽屉展开时，按 rightDrawerWidth 收缩原生视口右边界；
 * - 弹层 / 确认卡打开（modalCount > 0）时，先抓取当前画面静态快照，再隐藏并移出原生视口；
 * - modalCount 归零后立即恢复显示并按最新窗口尺寸重新贴合边界。
 */
export class ViewportCoordinator {
  private readonly host: ViewHostAdapter;
  private readonly onSnapshotChange?: (event: ModalSnapshotEvent) => void;
  private readonly onActiveTabChange?: (tabId: string | null) => void;
  private readonly snapshotTimeoutMs: number;

  private readonly views = new Map<string, ManagedViewportView>();
  private readonly destroyedIds = new Set<string>();
  private readonly modalSources = new Set<string>();

  private activeWebTabId: string | null = null;
  private attachedViewId: string | null = null;
  private contentRect: ContentRect = { x: 0, y: 0, width: 0, height: 0 };
  private rightDrawerWidth = 0;
  private modalCount = 0;
  private snapshotDataUrl: string | null = null;
  private snapshotSeq = 0;

  constructor(options: ViewportCoordinatorOptions) {
    this.host = options.host;
    this.onSnapshotChange = options.onSnapshotChange;
    this.onActiveTabChange = options.onActiveTabChange;
    this.snapshotTimeoutMs = options.snapshotTimeoutMs ?? DEFAULT_SNAPSHOT_TIMEOUT_MS;
  }

  getState(): ViewportComputedState {
    const effectiveRect = computeEffectiveRect(
      this.contentRect,
      this.rightDrawerWidth,
      this.host.getWindowSize(),
    );
    const hasActiveView =
      this.activeWebTabId !== null && this.views.has(this.activeWebTabId);
    const isViewVisible =
      hasActiveView &&
      this.modalCount === 0 &&
      effectiveRect.width > 0 &&
      effectiveRect.height > 0 &&
      this.attachedViewId === this.activeWebTabId;

    return {
      activeWebTabId: this.activeWebTabId,
      contentRect: { ...this.contentRect },
      effectiveRect,
      rightDrawerWidth: this.rightDrawerWidth,
      modalCount: this.modalCount,
      isViewVisible,
      snapshotDataUrl: this.snapshotDataUrl,
    };
  }

  hasView(tabId: string): boolean {
    return this.views.has(tabId);
  }

  listViewIds(): string[] {
    return Array.from(this.views.keys());
  }

  registerView(view: ManagedViewportView): void {
    const existing = this.views.get(view.id);
    if (existing && existing !== view) {
      this.unregisterView(view.id);
    }
    this.destroyedIds.delete(view.id);
    this.views.set(view.id, view);
    view.setVisible(false);
    this.applyState();
  }

  setActiveTab(tabId: string | null): ViewportComputedState {
    const nextId = tabId && this.views.has(tabId) ? tabId : null;
    if (this.activeWebTabId !== nextId) {
      this.activeWebTabId = nextId;
      this.onActiveTabChange?.(nextId);
      if (this.snapshotDataUrl !== null) {
        this.snapshotDataUrl = null;
        this.onSnapshotChange?.({
          tabId: nextId,
          dataUrl: null,
          modalCount: this.modalCount,
        });
      }
    }
    this.applyState();
    return this.getState();
  }

  updateLayout(layout: Partial<ViewportLayoutInput>): ViewportComputedState {
    if (layout.contentRect) {
      this.contentRect = sanitizeRect(layout.contentRect, this.contentRect);
    }
    if (typeof layout.rightDrawerWidth === 'number' && Number.isFinite(layout.rightDrawerWidth)) {
      this.rightDrawerWidth = Math.max(0, Math.round(layout.rightDrawerWidth));
    }
    if ('activeWebTabId' in layout) {
      const target = layout.activeWebTabId ?? null;
      const nextId = target && this.views.has(target) ? target : null;
      if (this.activeWebTabId !== nextId) {
        this.activeWebTabId = nextId;
        this.onActiveTabChange?.(nextId);
        if (this.snapshotDataUrl !== null) {
          this.snapshotDataUrl = null;
          this.onSnapshotChange?.({
            tabId: nextId,
            dataUrl: null,
            modalCount: this.modalCount,
          });
        }
      }
    }
    this.applyState();
    return this.getState();
  }

  handleWindowResize(): ViewportComputedState {
    this.applyState();
    return this.getState();
  }

  async setModalOverlayActive(
    active: boolean,
    sourceId?: string,
  ): Promise<ViewportComputedState> {
    if (sourceId) {
      if (active) {
        if (this.modalSources.has(sourceId)) {
          return this.getState();
        }
        this.modalSources.add(sourceId);
        return this.incrementModal();
      } else {
        if (!this.modalSources.delete(sourceId)) {
          return this.getState();
        }
        return this.decrementModal();
      }
    }

    return active ? this.incrementModal() : this.decrementModal();
  }

  unregisterView(tabId: string): boolean {
    const view = this.views.get(tabId);
    if (!view) {
      return false;
    }

    if (this.attachedViewId === tabId) {
      view.setVisible(false);
      this.host.detach(view);
      this.attachedViewId = null;
    }

    this.views.delete(tabId);
    if (this.activeWebTabId === tabId) {
      this.activeWebTabId = null;
      this.onActiveTabChange?.(null);
      if (this.snapshotDataUrl !== null) {
        this.snapshotDataUrl = null;
        this.onSnapshotChange?.({
          tabId: null,
          dataUrl: null,
          modalCount: this.modalCount,
        });
      }
    }

    if (!this.destroyedIds.has(tabId)) {
      this.destroyedIds.add(tabId);
      view.destroy();
    }

    this.applyState();
    return true;
  }

  disposeAll(): void {
    const ids = Array.from(this.views.keys());
    for (const id of ids) {
      this.unregisterView(id);
    }
    this.modalSources.clear();
    this.modalCount = 0;
    this.snapshotDataUrl = null;
    this.snapshotSeq += 1;
    this.activeWebTabId = null;
    this.attachedViewId = null;
  }

  private async incrementModal(): Promise<ViewportComputedState> {
    const prevCount = this.modalCount;
    this.modalCount += 1;
    const seq = ++this.snapshotSeq;

    if (prevCount === 0) {
      const activeView =
        this.activeWebTabId !== null ? this.views.get(this.activeWebTabId) ?? null : null;

      if (activeView && this.attachedViewId === activeView.id) {
        const snapshot = await captureWithTimeout(activeView, this.snapshotTimeoutMs);
        // Only apply snapshot if it is still the latest capture for an active modal on the same tab.
        if (
          this.snapshotSeq === seq &&
          this.modalCount > 0 &&
          this.activeWebTabId === activeView.id
        ) {
          this.snapshotDataUrl = snapshot;
          this.onSnapshotChange?.({
            tabId: activeView.id,
            dataUrl: snapshot,
            modalCount: this.modalCount,
          });
        }
      }
    }

    // Always recompute layout (even when snapshotSeq advanced due to nested modals or tab switches)
    // so native WebContentsView can never remain visible on top of a modal overlay.
    this.applyState();
    return this.getState();
  }

  private decrementModal(): ViewportComputedState {
    if (this.modalCount === 0) {
      return this.getState();
    }

    this.modalCount -= 1;
    this.snapshotSeq += 1;

    if (this.modalCount === 0) {
      this.snapshotDataUrl = null;
      this.onSnapshotChange?.({
        tabId: this.activeWebTabId,
        dataUrl: null,
        modalCount: 0,
      });
    }

    this.applyState();
    return this.getState();
  }

  private applyState(): void {
    const effectiveRect = computeEffectiveRect(
      this.contentRect,
      this.rightDrawerWidth,
      this.host.getWindowSize(),
    );

    const activeView =
      this.activeWebTabId !== null ? this.views.get(this.activeWebTabId) ?? null : null;
    const shouldShow =
      activeView !== null &&
      this.modalCount === 0 &&
      effectiveRect.width > 0 &&
      effectiveRect.height > 0;

    if (!shouldShow) {
      if (this.attachedViewId !== null) {
        const current = this.views.get(this.attachedViewId);
        if (current) {
          current.setVisible(false);
          this.host.detach(current);
        }
        this.attachedViewId = null;
      }
      return;
    }

    if (this.attachedViewId !== null && this.attachedViewId !== activeView.id) {
      const previous = this.views.get(this.attachedViewId);
      if (previous) {
        previous.setVisible(false);
        this.host.detach(previous);
      }
      this.attachedViewId = null;
    }

    if (this.attachedViewId !== activeView.id) {
      this.host.attach(activeView);
      this.attachedViewId = activeView.id;
    }

    activeView.setBounds(effectiveRect);
    activeView.setVisible(true);
  }
}
