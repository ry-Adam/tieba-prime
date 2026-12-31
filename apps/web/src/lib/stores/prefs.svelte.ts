import { desktop } from '../desktop-bridge';
import { loadPref, loadScopedPref, savePref, saveScopedPref } from '../utils/storage';
import { swrCache } from './swr-cache';

const READ_KEY = 'browse.readThreads';
const READ_LEGACY_KEYS = ['tp.browse.readThreads'] as const;
const READ_LIMIT = 400;

export const UI_SCALES = [85, 90, 100, 110, 120, 130] as const;
export type UiScale = (typeof UI_SCALES)[number];
export type ReadFontSize = 'sm' | 'md' | 'lg' | 'xl';
export type ThreadWidth = 'narrow' | 'standard' | 'wide' | 'full';
export type PostLayout = 'stream' | 'classic';
export type ImageSize = 'compact' | 'medium' | 'full';

export const READ_FONT_ORDER: readonly ReadFontSize[] = ['sm', 'md', 'lg', 'xl'];

export const READ_FONT_METRICS: Record<
  ReadFontSize,
  { px: number; lh: number; subPx: number; titlePx: number; floorPy: number; label: string; toast: string }
> = {
  sm: { px: 13, lh: 1.5, subPx: 11.5, titlePx: 14.5, floorPy: 8, label: '小', toast: '小号字体' },
  md: { px: 13.5, lh: 1.55, subPx: 12, titlePx: 15.5, floorPy: 10, label: '标准', toast: '中号字体' },
  lg: { px: 15, lh: 1.65, subPx: 13, titlePx: 17, floorPy: 14, label: '大', toast: '大号字体' },
  xl: { px: 16.5, lh: 1.7, subPx: 14, titlePx: 18.5, floorPy: 16, label: '特大', toast: '特大号字体' },
};

export const THREAD_WIDTH_CLASSES: Record<ThreadWidth, { cls: string; label: string }> = {
  narrow: { cls: 'max-w-[820px]', label: '聚焦' },
  standard: { cls: 'max-w-[1040px]', label: '舒展' },
  wide: { cls: 'max-w-[1280px]', label: '宽屏' },
  full: { cls: 'max-w-none', label: '通栏' },
};

export const IMAGE_SIZE_MAX_HEIGHT: Record<ImageSize, number | null> = {
  compact: 280,
  medium: 460,
  full: null,
};

function validOneOf<T extends string | number>(val: unknown, list: readonly T[], fallback: T): T {
  return list.includes(val as T) ? (val as T) : fallback;
}

/** 轻量阅读习惯偏好（本地存储，零服务端依赖） */
class ReadingPrefs {
  hideIpLocation = $state<boolean>(loadPref('browse.hideIp', false));
  autoExpandShortComments = $state<boolean>(loadPref('browse.autoExpandComments', false));
  uiScale = $state<UiScale>(validOneOf(loadPref('ui.scale', 100), UI_SCALES, 100));
  fontSize = $state<ReadFontSize>(validOneOf(loadPref('read.fontSize', 'md'), ['sm', 'md', 'lg', 'xl'], 'md'));
  threadWidth = $state<ThreadWidth>(
    validOneOf(loadPref('read.threadWidth', 'standard'), ['narrow', 'standard', 'wide', 'full'], 'standard'),
  );
  postLayout = $state<PostLayout>(validOneOf(loadPref('read.postLayout', 'stream'), ['stream', 'classic'], 'stream'));
  imageSize = $state<ImageSize>(validOneOf(loadPref('read.imageSize', 'medium'), ['compact', 'medium', 'full'], 'medium'));
  #scope = swrCache.scope;
  #readIds = $state<number[]>(loadScopedPref<number[]>(swrCache.scope, READ_KEY, [], READ_LEGACY_KEYS));
  #readSet = $derived(new Set(this.#readIds));

  constructor() {
    swrCache.onScopeChange((scope) => this.setAccountScope(scope));
  }

  get readFontPx(): number {
    return READ_FONT_METRICS[this.fontSize].px;
  }

  get readLineHeight(): number {
    return READ_FONT_METRICS[this.fontSize].lh;
  }

  get threadWidthClass(): string {
    return THREAD_WIDTH_CLASSES[this.threadWidth].cls;
  }

  get imageMaxHeight(): number | null {
    return IMAGE_SIZE_MAX_HEIGHT[this.imageSize];
  }

  setHideIpLocation(value: boolean): void {
    this.hideIpLocation = value;
    savePref('browse.hideIp', value);
  }

  setAutoExpandShortComments(value: boolean): void {
    this.autoExpandShortComments = value;
    savePref('browse.autoExpandComments', value);
  }

  setUiScale(value: UiScale): void {
    this.uiScale = validOneOf(value, UI_SCALES, 100);
    savePref('ui.scale', this.uiScale);
  }

  stepUiScale(delta: 1 | -1): UiScale {
    const idx = UI_SCALES.indexOf(this.uiScale);
    const base = idx >= 0 ? idx : 2;
    const next = UI_SCALES[Math.min(UI_SCALES.length - 1, Math.max(0, base + delta))];
    this.setUiScale(next);
    return next;
  }

  resetUiScale(): UiScale {
    this.setUiScale(100);
    return 100;
  }

  setFontSize(value: ReadFontSize): void {
    this.fontSize = validOneOf(value, ['sm', 'md', 'lg', 'xl'], 'md');
    savePref('read.fontSize', this.fontSize);
  }

  stepFontSize(delta: 1 | -1): { size: ReadFontSize; changed: boolean; toast: string } {
    const idx = READ_FONT_ORDER.indexOf(this.fontSize);
    const nextIdx = Math.max(0, Math.min(READ_FONT_ORDER.length - 1, (idx < 0 ? 1 : idx) + delta));
    const next = READ_FONT_ORDER[nextIdx];
    const changed = next !== this.fontSize;
    if (changed) this.setFontSize(next);
    return { size: next, changed, toast: READ_FONT_METRICS[next].toast };
  }

  setThreadWidth(value: ThreadWidth): void {
    this.threadWidth = validOneOf(value, ['narrow', 'standard', 'wide', 'full'], 'standard');
    savePref('read.threadWidth', this.threadWidth);
  }

  setPostLayout(value: PostLayout): void {
    this.postLayout = validOneOf(value, ['stream', 'classic'], 'stream');
    savePref('read.postLayout', this.postLayout);
  }

  setImageSize(value: ImageSize): void {
    this.imageSize = validOneOf(value, ['compact', 'medium', 'full'], 'medium');
    savePref('read.imageSize', this.imageSize);
  }

  applyToDocument(): void {
    if (typeof document === 'undefined') return;
    const root = document.documentElement;
    const m = READ_FONT_METRICS[this.fontSize];
    root.style.setProperty('--read-font-size', `${m.px / 16}rem`);
    root.style.setProperty('--read-body-size', `${m.px / 16}rem`);
    root.style.setProperty('--read-line-height', String(m.lh));
    root.style.setProperty('--read-sub-size', `${m.subPx / 16}rem`);
    root.style.setProperty('--read-title-size', `${m.titlePx / 16}rem`);
    root.style.setProperty('--read-floor-py', `${m.floorPy / 16}rem`);
    const handledNatively = desktop.setZoomFactor(this.uiScale / 100);
    if (handledNatively) {
      root.style.fontSize = '';
    } else {
      root.style.fontSize = `${(this.uiScale / 100) * 16}px`;
    }
  }

  setAccountScope(scope: string): void {
    const next = scope || 'guest';
    if (next === this.#scope) return;
    this.#scope = next;
    this.#readIds = loadScopedPref<number[]>(next, READ_KEY, [], READ_LEGACY_KEYS);
  }

  isRead(tid: number): boolean {
    return this.#readSet.has(tid);
  }

  markRead(tid: number): void {
    if (!tid || this.#readSet.has(tid)) return;
    this.#readIds = [tid, ...this.#readIds].slice(0, READ_LIMIT);
    saveScopedPref(this.#scope, READ_KEY, this.#readIds);
  }

  clearRead(): void {
    this.#readIds = [];
    saveScopedPref(this.#scope, READ_KEY, []);
  }
}

export const readingPrefs = new ReadingPrefs();
