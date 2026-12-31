import { type Locator, type Page, type TestInfo } from '@playwright/test';
import { expect, test } from '../helpers/fixtures';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  SELECTORS,
  closeAssistant,
  closePalette,
  closeProfile,
  closeSidebarDrawer,
  findServerBinary,
  isMobileViewport,
  navigateToPage,
  openAssistant,
  openPalette,
  openSidebarDrawer,
  startFreshServer,
  waitForAppReady,
  type FreshServerHandle,
} from '../helpers/app';
import { attachHealthTracker, auditDomHealth, syncNativeDialogCalls } from '../helpers/dom-health';
import {
  MobileEventCollector,
  RUNTIME_EVENT_TRACER_INIT_SCRIPT,
  UiStateSpaceCrawler,
  auditMobileLayoutHealth,
  captureRuntimeEventSnapshot,
  computeUiStateFingerprint,
  getStateSpaceCrawlConfig,
  mergeRuntimeEventSnapshots,
  probeInputsAndIme,
  probeLongPressContextMenu,
  probeNativeBack,
  probeOrientationRotate,
  probeScrollAndSwipe,
  runBlindSpotEventProbes,
  startV8JsCoverage,
  summarizeV8JsCoverage,
  writeMobileCoverageReports,
  type JsCoverageSummary,
  type RawV8CoverageEntries,
  type V8CoverageHandle,
} from '../helpers/mobile-coverage';
import {
  analyzeUiAstInventory,
  summarizeRuntimeEventCoverage,
  type RuntimeEventCoverageSummary,
  type RuntimeEventSnapshot,
  type UiAstInventory,
} from '../helpers/ui-ast-inventory';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(__dirname, '../../..');
const ARTIFACTS_DIR = path.resolve(__dirname, '../artifacts');

/** 统一实时交互控件选择器：严禁维护手工按钮清单，所有按钮/页签/开关/单选/下拉/链接均由运行时 DOM 动态发现 */
const INTERACTIVE_SELECTOR = [
  'button',
  'button:has(img)',
  'a[href]',
  '[role="button"]',
  'img[role="button"]',
  '[data-lightbox]',
  '.image-grid img',
  'figure img',
  '[role="tab"]',
  '[role="switch"]',
  '[role="checkbox"]',
  '[role="radio"]',
  '[role="menuitem"]',
  'summary',
  'select',
  'input[type="checkbox"]',
  'input[type="radio"]',
].join(', ');

const OVERLAY_SELECTOR = [
  'dialog[open]',
  '[role="dialog"]',
  '[role="alertdialog"]',
  '[role="menu"]',
  '[role="listbox"]',
  'aside[aria-label]',
  'aside.vv-drawer',
  'aside.fixed',
].join(', ');

/** 破坏性/不可逆操作保护词（仅作用于动作按钮/菜单项，不拦截页签与单选标签） */
const DESTRUCTIVE_RE =
  /删并封|删帖|删除|移除|清空|解绑|注销|退出登录|退出账号|永久封禁|立即封禁|封禁\s*\d+|解封|停用|撤销|取消关注|放弃|拉黑|恢复默认|导出脱敏|导出全部/;

/** 外部跳转/原生外壳/强联网同步操作保护词 */
const EXTERNAL_ACTION_RE =
  /用网页打开|打开网页|查看原图|打开原图|在浏览器打开|打开安装目录|安全软件误报排查|更新目录|更新厂商目录|立即同步|预扫关注列表|扫描个人发帖/;

/** 关闭/返回类控件（延迟到作用域末尾探测或由退出校验接管） */
const CLOSER_RE = /^(关闭|关闭助手|关闭档案|关闭弹层|返回|返回上一页|取消|收起|后退)$/;

type ControlStatus = 'PASS' | 'GUARDED' | 'DEAD' | 'ERROR';

interface ControlProvenance {
  domId: string;
  tag: string;
  role: string;
  label: string;
  text: string;
  ariaLabel: string;
  title: string;
  testId: string;
  heading: string;
  classHint: string;
  href: string;
  inputType: string;
  isSwitch: boolean;
  isCheckbox: boolean;
  isSelect: boolean;
  isTabLike: boolean;
  isPressedToggle: boolean;
  isDisabled: boolean;
  isExternal: boolean;
  isDestructive: boolean;
  isCloser: boolean;
  alreadySelected: boolean;
  dedupeKey: string;
}

interface ControlRecord {
  route: string;
  tag: string;
  role: string;
  label: string;
  text: string;
  ariaLabel: string;
  title: string;
  testId: string;
  heading: string;
  classHint: string;
  href: string;
  status: ControlStatus;
  reaction: string;
  note: string;
}

interface DomSnapshot {
  url: string;
  theme: string;
  mainLabel: string;
  overlayKeys: string[];
  toastText: string;
  mutationCount: number;
  mutationSummary: string[];
  focusDesc: string;
  scrollSig: string;
  clipboardCount: number;
  target: {
    ariaExpanded: string | null;
    ariaSelected: string | null;
    ariaChecked: string | null;
    ariaPressed: string | null;
    ariaCurrent: string | null;
    open: boolean;
    checked: boolean;
    value: string;
    siblingPressedSig: string;
  } | null;
}

interface SideEffectTracker {
  recentRequests: Array<{ ts: number; method: string; path: string }>;
  lastFileChooserAt: number;
  lastDownloadName: string;
  lastDownloadAt: number;
  lastPopupUrl: string;
  lastPopupAt: number;
  dispose: () => void;
}

declare global {
  interface Window {
    __tpAuditInstalled?: boolean;
    __tpAuditMutations?: number;
    __tpAuditSamples?: string[];
    __tpAuditIgnoredTarget?: Element | null;
    __tpAuditClipboardCount?: number;
  }
}

interface ProbeContext {
  page: Page;
  isTouch: boolean;
  mobile: MobileEventCollector | null;
  records: ControlRecord[];
  seenControls: Set<string>;
  seenOverlayScopes: Set<string>;
  effects: SideEffectTracker;
}

function escapeMd(text: string): string {
  return (text || '-').replace(/\|/g, '\\|').replace(/\r?\n/g, ' ').trim() || '-';
}

function shortProv(r: ControlRecord): string {
  const parts = [`[${r.route}]`, `<${r.tag} role="${r.role}">`];
  if (r.label) parts.push(`label="${r.label}"`);
  if (r.testId) parts.push(`testid="${r.testId}"`);
  if (r.heading) parts.push(`heading="${r.heading}"`);
  if (r.classHint) parts.push(`class="${r.classHint}"`);
  return parts.join(' ');
}

function attachSideEffectTracker(page: Page): SideEffectTracker {
  const recentRequests: Array<{ ts: number; method: string; path: string }> = [];
  let lastFileChooserAt = 0;
  let lastDownloadName = '';
  let lastDownloadAt = 0;
  let lastPopupUrl = '';
  let lastPopupAt = 0;

  const onRequest = (req: import('@playwright/test').Request) => {
    const url = req.url();
    if (!/^https?:/.test(url)) return;
    let pathname = url;
    try {
      const parsed = new URL(url);
      pathname = `${parsed.pathname}${parsed.search ? '?...' : ''}`;
    } catch {
      // keep raw
    }
    // 忽略长连接 SSE 心跳与纯静态字体/图标缓存噪音
    if (pathname.includes('/api/events') || /\.(woff2?|png|svg|ico|css|js)$/.test(pathname)) return;
    recentRequests.push({ ts: Date.now(), method: req.method(), path: pathname });
    if (recentRequests.length > 80) recentRequests.shift();
  };

  const onFileChooser = (fc: import('@playwright/test').FileChooser) => {
    lastFileChooserAt = Date.now();
    void fc.setFiles([]).catch(() => {});
  };

  const onDownload = (dl: import('@playwright/test').Download) => {
    lastDownloadAt = Date.now();
    lastDownloadName = dl.suggestedFilename() || 'file';
    void dl.cancel().catch(() => {});
  };

  const onPopup = (popup: Page) => {
    lastPopupAt = Date.now();
    lastPopupUrl = popup.url() || 'popup';
    void popup.close().catch(() => {});
  };

  page.on('request', onRequest);
  page.on('filechooser', onFileChooser);
  page.on('download', onDownload);
  page.context().on('page', onPopup);

  return {
    recentRequests,
    get lastFileChooserAt() {
      return lastFileChooserAt;
    },
    get lastDownloadName() {
      return lastDownloadName;
    },
    get lastDownloadAt() {
      return lastDownloadAt;
    },
    get lastPopupUrl() {
      return lastPopupUrl;
    },
    get lastPopupAt() {
      return lastPopupAt;
    },
    dispose() {
      page.off('request', onRequest);
      page.off('filechooser', onFileChooser);
      page.off('download', onDownload);
      page.context().off('page', onPopup);
    },
  };
}

/** 注入实时 DOM 变更观测器与剪贴板调用侦测（零入侵，忽略 data-tp-probe 标记噪音） */
async function installAuditObservers(page: Page): Promise<void> {
  await page.addInitScript(() => {
    window.__tpAuditMutations = 0;
    window.__tpAuditSamples = [];
    window.__tpAuditIgnoredTarget = null;
    window.__tpAuditClipboardCount = 0;

    // 侦测复制类按钮调用 navigator.clipboard.writeText（无头模式下剪贴板权限可能受限）
    try {
      const origClipboard = navigator.clipboard;
      if (origClipboard && typeof origClipboard.writeText === 'function') {
        const origWrite = origClipboard.writeText.bind(origClipboard);
        origClipboard.writeText = (text: string) => {
          window.__tpAuditClipboardCount = (window.__tpAuditClipboardCount || 0) + 1;
          return origWrite(text).catch(() => {});
        };
      }
    } catch {
      // ignore read-only clipboard in strict environments
    }

    const pushSample = (msg: string) => {
      const list = window.__tpAuditSamples || (window.__tpAuditSamples = []);
      if (list.length < 12 && !list.includes(msg)) list.push(msg);
    };

    const bootObserver = () => {
      if (window.__tpAuditInstalled || !document.documentElement) return;
      window.__tpAuditInstalled = true;
      const obs = new MutationObserver((records) => {
        for (const m of records) {
          if (m.type === 'attributes') {
            if (m.attributeName === 'data-tp-probe') continue;
            const target = m.target instanceof Element ? m.target : null;
            if (!target) continue;
            // 忽略被点击按钮自身 hover/ripple 样式变化，避免假阳性
            if (
              window.__tpAuditIgnoredTarget &&
              target === window.__tpAuditIgnoredTarget &&
              (m.attributeName === 'class' || m.attributeName === 'style')
            ) {
              continue;
            }
            // 忽略正在播放骨架/加载动画节点的 class 噪音
            if (
              m.attributeName === 'class' &&
              (target.classList.contains('animate-spin') || target.classList.contains('animate-pulse'))
            ) {
              continue;
            }
            const nextVal = target.getAttribute(m.attributeName || '') ?? '';
            window.__tpAuditMutations = (window.__tpAuditMutations || 0) + 1;
            pushSample(`attr:${target.tagName.toLowerCase()}.${m.attributeName}=${nextVal.slice(0, 24)}`);
          } else if (m.type === 'childList') {
            if (m.addedNodes.length === 0 && m.removedNodes.length === 0) continue;
            window.__tpAuditMutations = (window.__tpAuditMutations || 0) + 1;
            const addedTag = Array.from(m.addedNodes)
              .filter((n): n is Element => n instanceof Element)
              .slice(0, 2)
              .map((el) => el.getAttribute('role') || el.getAttribute('data-testid') || el.tagName.toLowerCase())
              .join(',');
            pushSample(addedTag ? `dom:+${addedTag}` : `dom:+${m.addedNodes.length}/-${m.removedNodes.length}`);
          } else if (m.type === 'characterData') {
            window.__tpAuditMutations = (window.__tpAuditMutations || 0) + 1;
            pushSample(`text:${(m.target.textContent || '').trim().slice(0, 20)}`);
          }
        }
      });
      obs.observe(document.documentElement, {
        subtree: true,
        childList: true,
        attributes: true,
        characterData: true,
      });
    };

    if (document.readyState === 'loading') {
      document.addEventListener('DOMContentLoaded', bootObserver, { once: true });
    } else {
      bootObserver();
    }
  });
}

async function clearProbeStamps(page: Page): Promise<void> {
  await page.evaluate(() => {
    document.querySelectorAll('[data-tp-probe]').forEach((el) => el.removeAttribute('data-tp-probe'));
  });
}

async function readOverlayKeys(page: Page): Promise<string[]> {
  return page.evaluate((sel) => {
    const out: string[] = [];
    const seen = new Set<Element>();
    for (const el of Array.from(document.querySelectorAll(sel))) {
      if (seen.has(el)) continue;
      seen.add(el);
      const htmlEl = el as HTMLElement;
      const cs = window.getComputedStyle(htmlEl);
      if (cs.display === 'none' || cs.visibility === 'hidden' || Number(cs.opacity) === 0) continue;
      if (el.getAttribute('data-sidebar-state') === 'closed') continue;
      if (el.getAttribute('data-sidebar-mode') === 'hidden' || el.getAttribute('data-sidebar-mode') === 'pinned') continue;
      const rect = htmlEl.getBoundingClientRect();
      if (rect.width < 12 || rect.height < 12) continue;
      const tag = el.tagName.toLowerCase();
      const role = el.getAttribute('role') || '';
      const label =
        el.getAttribute('aria-label') ||
        el.querySelector('[role="dialog"][aria-label]')?.getAttribute('aria-label') ||
        htmlEl.querySelector('h1, h2, h3')?.textContent?.trim() ||
        el.getAttribute('data-testid') ||
        role ||
        tag;
      out.push(`${tag}:${role}:${label.replace(/\s+/g, ' ').slice(0, 32)}`);
    }
    return out;
  }, OVERLAY_SELECTOR);
}

async function captureSnapshot(page: Page, targetDomId?: string): Promise<DomSnapshot> {
  return page.evaluate(
    ({ domId, overlaySel }) => {
      const targetEl = domId ? document.querySelector(`[data-tp-probe="${domId}"]`) : null;
      window.__tpAuditIgnoredTarget = targetEl;

      const activeMain = Array.from(document.querySelectorAll('main')).find((m) => {
        const cs = window.getComputedStyle(m);
        return !m.classList.contains('hidden') && cs.display !== 'none' && cs.visibility !== 'hidden';
      });
      const mainLabel =
        activeMain?.getAttribute('aria-label') ||
        activeMain?.getAttribute('data-testid') ||
        activeMain?.querySelector('h1, h2')?.textContent?.trim().slice(0, 32) ||
        '';

      const overlayKeys: string[] = [];
      for (const el of Array.from(document.querySelectorAll(overlaySel))) {
        const htmlEl = el as HTMLElement;
        const cs = window.getComputedStyle(htmlEl);
        if (cs.display === 'none' || cs.visibility === 'hidden' || Number(cs.opacity) === 0) continue;
        if (el.getAttribute('data-sidebar-state') === 'closed') continue;
        if (el.getAttribute('data-sidebar-mode') === 'hidden') continue;
        const rect = htmlEl.getBoundingClientRect();
        if (rect.width < 12 || rect.height < 12) continue;
        const tag = el.tagName.toLowerCase();
        const role = el.getAttribute('role') || '';
        const label =
          el.getAttribute('aria-label') ||
          htmlEl.querySelector('h1, h2, h3')?.textContent?.trim() ||
          el.getAttribute('data-testid') ||
          role ||
          tag;
        overlayKeys.push(`${tag}:${role}:${label.replace(/\s+/g, ' ').slice(0, 32)}`);
      }

      const toastText = Array.from(document.querySelectorAll('[role="status"], [role="alert"], [data-testid*="toast"]'))
        .map((n) => (n as HTMLElement).innerText?.replace(/\s+/g, ' ').trim() || '')
        .filter(Boolean)
        .join(' | ')
        .slice(0, 120);

      const ae = document.activeElement as HTMLElement | null;
      const focusDesc = ae && ae !== document.body
        ? `${ae.tagName.toLowerCase()}:${(ae.getAttribute('aria-label') || ae.getAttribute('data-testid') || ae.getAttribute('placeholder') || ae.innerText || '').trim().slice(0, 20)}`
        : '';

      const scrollSig = [
        `win:${Math.round(window.scrollY)}`,
        ...Array.from(document.querySelectorAll('.scroll-y, [class*="overflow-y-auto"], main'))
          .slice(0, 12)
          .map((el, i) => `${i}:${Math.round(el.scrollTop)}:${Math.round(el.scrollLeft)}`),
      ].join(',');

      let target: DomSnapshot['target'] = null;
      if (targetEl) {
        const htmlT = targetEl as HTMLInputElement & HTMLDetailsElement & HTMLElement;
        const parentGroup = targetEl.parentElement;
        const siblingPressedSig = parentGroup
          ? Array.from(parentGroup.querySelectorAll('[aria-pressed], [aria-selected], [aria-checked]'))
              .filter((el) => el !== targetEl)
              .map((el) => `${el.getAttribute('aria-pressed') ?? ''}/${el.getAttribute('aria-selected') ?? ''}/${el.getAttribute('aria-checked') ?? ''}`)
              .join('|')
          : '';
        target = {
          ariaExpanded: targetEl.getAttribute('aria-expanded'),
          ariaSelected: targetEl.getAttribute('aria-selected'),
          ariaChecked: targetEl.getAttribute('aria-checked'),
          ariaPressed: targetEl.getAttribute('aria-pressed'),
          ariaCurrent: targetEl.getAttribute('aria-current'),
          open: Boolean(htmlT.open),
          checked: Boolean(htmlT.checked),
          value: typeof htmlT.value === 'string' ? htmlT.value : '',
          siblingPressedSig,
        };
      }

      return {
        url: location.href,
        theme: `${document.documentElement.getAttribute('data-theme') ?? ''}|${document.documentElement.className}`,
        mainLabel,
        overlayKeys,
        toastText,
        mutationCount: window.__tpAuditMutations || 0,
        mutationSummary: (window.__tpAuditSamples || []).slice(),
        focusDesc,
        scrollSig,
        clipboardCount: window.__tpAuditClipboardCount || 0,
        target,
      };
    },
    { domId: targetDomId, overlaySel: OVERLAY_SELECTOR },
  );
}

async function resetMutationCounter(page: Page): Promise<void> {
  await page.evaluate(() => {
    window.__tpAuditMutations = 0;
    window.__tpAuditSamples = [];
  });
}

function diffReaction(
  before: DomSnapshot,
  after: DomSnapshot,
  effects: SideEffectTracker,
  clickTs: number,
): string[] {
  const reasons: string[] = [];

  if (after.url !== before.url) {
    reasons.push(`url:${after.url.replace(/^https?:\/\/[^/]+/, '')}`);
  }
  if (after.theme !== before.theme) {
    reasons.push(`theme:${after.theme.split('|')[0] || 'changed'}`);
  }
  if (after.mainLabel !== before.mainLabel) {
    reasons.push(`main:${before.mainLabel || '?'}->${after.mainLabel || '?'}`);
  }

  const beforeOvSet = new Set(before.overlayKeys);
  const afterOvSet = new Set(after.overlayKeys);
  const addedOv = after.overlayKeys.filter((k) => !beforeOvSet.has(k));
  const removedOv = before.overlayKeys.filter((k) => !afterOvSet.has(k));
  if (addedOv.length > 0) reasons.push(`overlay+:${addedOv[0]}`);
  if (removedOv.length > 0) reasons.push(`overlay-:${removedOv[0]}`);

  if (after.toastText && after.toastText !== before.toastText) {
    reasons.push(`toast:${after.toastText.slice(0, 32)}`);
  }

  if (before.target && after.target) {
    const bt = before.target;
    const at = after.target;
    for (const key of ['ariaExpanded', 'ariaSelected', 'ariaChecked', 'ariaPressed', 'ariaCurrent'] as const) {
      if (bt[key] !== at[key]) reasons.push(`${key}:${bt[key] ?? 'null'}->${at[key] ?? 'null'}`);
    }
    if (bt.checked !== at.checked) reasons.push(`checked:${bt.checked}->${at.checked}`);
    if (bt.open !== at.open) reasons.push(`open:${bt.open}->${at.open}`);
    if (bt.value !== at.value) reasons.push(`value:${bt.value}->${at.value}`);
  }

  const newReqs = effects.recentRequests.filter((r) => r.ts >= clickTs);
  if (newReqs.length > 0) {
    reasons.push(`net:${newReqs[0].method} ${newReqs[0].path.slice(0, 40)}`);
  }

  if (effects.lastFileChooserAt >= clickTs) reasons.push('filechooser');
  if (effects.lastDownloadAt >= clickTs) reasons.push(`download:${effects.lastDownloadName}`);
  if (effects.lastPopupAt >= clickTs) reasons.push(`popup:${effects.lastPopupUrl.slice(0, 32)}`);
  if (after.clipboardCount > before.clipboardCount) reasons.push('clipboard:write');

  if (after.focusDesc && after.focusDesc !== before.focusDesc && /^(input|textarea|select):/.test(after.focusDesc)) {
    reasons.push(`focus:${after.focusDesc}`);
  }
  if (after.scrollSig !== before.scrollSig) {
    reasons.push('scroll');
  }
  if (after.mutationCount > before.mutationCount) {
    const sample = after.mutationSummary.slice(0, 2).join('; ');
    reasons.push(sample ? `dom:${sample}` : `dom:+${after.mutationCount - before.mutationCount}`);
  }

  return reasons;
}

/** 动态枚举作用域内所有可见交互控件，并附带完整溯源信息（route / tag / role / text / aria / testid / heading / classHint） */
async function enumerateLiveControls(
  scope: Locator,
  routeName: string,
  stampPrefix: string,
): Promise<ControlProvenance[]> {
  return scope.evaluate(
    (root, { selector, route, prefix, destructiveSrc, externalSrc, closerSrc }) => {
      const destructiveRe = new RegExp(destructiveSrc);
      const externalRe = new RegExp(externalSrc);
      const closerRe = new RegExp(closerSrc);
      const utilityRe =
        /^(flex|inline-flex|grid|block|inline|hidden|items-|justify-|content-|gap-|p[xytrbl]?-|m[xytrbl]?-|w-|h-|min-|max-|size-|text-|font-|leading-|tracking-|rounded|border|bg-|ring|shadow|overflow|shrink|grow|basis|relative|absolute|fixed|sticky|inset|top-|left-|right-|bottom-|z-|transition|duration|hover:|focus:|active:|max-md:|md:|sm:|lg:|xl:|@[a-z0-9[\]-]+:|pointer-|cursor-|select-|whitespace-|truncate|tabular-nums|opacity-|fill-|stroke-|col-|row-|space-|divide-)/;

      const isVisible = (el: Element): boolean => {
        const htmlEl = el as HTMLElement;
        if (htmlEl.hidden) return false;
        if (el.closest('.hidden, [hidden], [inert], [aria-hidden="true"]')) return false;
        const cs = window.getComputedStyle(htmlEl);
        if (cs.display === 'none' || cs.visibility === 'hidden' || Number(cs.opacity) === 0) return false;
        if (cs.pointerEvents === 'none') return false;
        const rect = htmlEl.getBoundingClientRect();
        return rect.width >= 2 && rect.height >= 2;
      };

      const findHeading = (el: Element): string => {
        let cur: Element | null = el;
        let depth = 0;
        while (cur && cur !== root.parentElement && depth < 7) {
          const prev = cur.previousElementSibling;
          if (prev && /^(H[1-4]|LEGEND)$/.test(prev.tagName)) {
            return (prev.textContent || '').replace(/\s+/g, ' ').trim().slice(0, 28);
          }
          const headingChild: Element | null =
            cur.tagName === 'SECTION' || cur.tagName === 'FIELDSET' || cur.tagName === 'HEADER' || cur.tagName === 'ASIDE' || cur.tagName === 'DIALOG'
              ? cur.querySelector(':scope > h1, :scope > h2, :scope > h3, :scope > h4, :scope > legend, :scope > header h1, :scope > header h2, :scope > header h3, :scope > div > h1, :scope > div > h2, :scope > div > h3')
              : null;
          if (headingChild && headingChild !== el) {
            const t = (headingChild.textContent || '').replace(/\s+/g, ' ').trim();
            if (t) return t.slice(0, 28);
          }
          const aria = cur.getAttribute('aria-label');
          if (aria && /^(NAV|SECTION|ASIDE|DIALOG|MAIN|FORM|DIV)$/.test(cur.tagName) && cur !== el) {
            return aria.replace(/\s+/g, ' ').trim().slice(0, 28);
          }
          cur = cur.parentElement;
          depth += 1;
        }
        return root.getAttribute('aria-label') || root.tagName.toLowerCase();
      };

      const buildClassHint = (el: Element): string => {
        const cls = typeof el.className === 'string' ? el.className : '';
        const tokens = cls.split(/\s+/).filter(Boolean);
        const semantic = tokens.filter((t) => !utilityRe.test(t) && !t.includes('[') && t.length <= 28);
        return (semantic.length > 0 ? semantic : tokens.filter((t) => !t.includes('['))).slice(0, 3).join('.');
      };

      const nodes = Array.from(root.querySelectorAll(selector));
      const out: ControlProvenance[] = [];
      let seq = 0;

      for (const el of nodes) {
        if (!isVisible(el)) continue;
        // 若按钮位于某个原生嵌套控件内（例如 a > button），保留实际可点的叶子，避免重复点击
        const tag = el.tagName.toLowerCase();
        const role =
          el.getAttribute('role') ||
          (tag === 'a'
            ? 'link'
            : tag === 'input'
              ? (el as HTMLInputElement).type || 'input'
              : tag);
        const htmlEl = el as HTMLElement;
        const inputEl = tag === 'input' ? (el as HTMLInputElement) : null;
        const disableableEl = el as HTMLButtonElement | HTMLInputElement | HTMLSelectElement;
        const ariaLabel = (el.getAttribute('aria-label') || '').replace(/\s+/g, ' ').trim();
        const title = (el.getAttribute('title') || '').replace(/\s+/g, ' ').trim();
        const alt = (el.getAttribute('alt') || '').replace(/\s+/g, ' ').trim();
        const text = (htmlEl.innerText || el.textContent || '').replace(/\s+/g, ' ').trim().slice(0, 40);
        const testId = (el.getAttribute('data-testid') || '').trim();
        const href = el.getAttribute('href') || '';
        const inputType = inputEl ? (inputEl.type || '').toLowerCase() : '';
        const rawLabel = ariaLabel || title || text || alt || testId || `<${tag}:${seq}>`;
        const label = rawLabel.slice(0, 48);

        const isDisabled =
          disableableEl.disabled === true || el.getAttribute('aria-disabled') === 'true';
        const isSwitch = role === 'switch';
        const isCheckbox = role === 'checkbox' || inputType === 'checkbox';
        const isSelect = tag === 'select';
        const isTabLike = role === 'tab' || role === 'radio';
        const isPressedToggle = !isSwitch && !isCheckbox && !isTabLike && el.hasAttribute('aria-pressed');
        const hasPressedSibling =
          el.getAttribute('aria-pressed') === 'true' &&
          Boolean(el.parentElement?.querySelector('[aria-pressed="false"]'));
        const alreadySelected =
          el.getAttribute('aria-selected') === 'true' ||
          el.getAttribute('aria-checked') === 'true' ||
          el.getAttribute('aria-current') === 'page' ||
          el.getAttribute('aria-current') === 'true' ||
          hasPressedSibling;

        const heading = findHeading(el);
        const classHint = buildClassHint(el);

        let isExternal = false;
        if (tag === 'a' && href) {
          if (/^(mailto:|tel:|javascript:)/i.test(href) || el.getAttribute('target') === '_blank') {
            isExternal = true;
          } else {
            try {
              const resolved = new URL(href, location.href);
              if (resolved.origin !== location.origin) isExternal = true;
            } catch {
              isExternal = false;
            }
          }
        }
        if (externalRe.test(`${ariaLabel} ${title} ${text}`)) {
          isExternal = true;
        }

        const isNavListItem =
          /^msg-cat-|^thread-|^forum-/.test(testId) ||
          el.hasAttribute('aria-current') ||
          Boolean(el.closest('nav, [role="tablist"], [role="radiogroup"]'));
        const destructiveProbeText = `${ariaLabel} ${title} ${text.length <= 20 ? text : ''}`;
        const isDestructive =
          !isTabLike &&
          !isSwitch &&
          !isCheckbox &&
          !isNavListItem &&
          destructiveRe.test(destructiveProbeText);

        const isCloser =
          !isTabLike &&
          !isSwitch &&
          !isCheckbox &&
          (closerRe.test(ariaLabel) || closerRe.test(text) || /^close|back/i.test(testId));

        // 归一化数字与时间，将信息流内重复同类卡片控件折叠为代表样本，加速 CI 审计且不遗漏任何控件类型
        const normalizedTestId = testId.replace(/\d+/g, '#');
        const normalizedLabel = label
          .replace(/\d+\s*(分钟|小时|天|秒|月|年)前/g, '#$1前')
          .replace(/\d{4}-\d{2}-\d{2}/g, 'DATE')
          .replace(/\d+/g, '#');
        const rawGroup = route.split(' / ')[0];
        const groupHint =
          rawGroup === 'forums-hub'
            ? 'home'
            : rawGroup === 'rules-advanced'
              ? 'rules'
              : rawGroup;
        const dedupeKey = `${groupHint}|${heading}|${tag}|${role}|${normalizedTestId}|${normalizedLabel}`;

        const domId = `${prefix}-${seq}`;
        el.setAttribute('data-tp-probe', domId);
        seq += 1;

        out.push({
          domId,
          tag,
          role,
          label,
          text,
          ariaLabel,
          title,
          testId,
          heading,
          classHint,
          href,
          inputType,
          isSwitch,
          isCheckbox,
          isSelect,
          isTabLike,
          isPressedToggle,
          isDisabled,
          isExternal,
          isDestructive,
          isCloser,
          alreadySelected,
          dedupeKey,
        });
      }
      return out;
    },
    {
      selector: INTERACTIVE_SELECTOR,
      route: routeName,
      prefix: stampPrefix,
      destructiveSrc: DESTRUCTIVE_RE.source,
      externalSrc: EXTERNAL_ACTION_RE.source,
      closerSrc: CLOSER_RE.source,
    },
  );
}

/** 滚入视口并执行真实热区命中校验（返回 null 表示可正常点击/轻触，否则返回错误信息） */
async function hitTestControl(target: Locator): Promise<string | null> {
  return target.evaluate((el) => {
    el.scrollIntoView({ block: 'center', inline: 'nearest' });
    const rect = el.getBoundingClientRect();
    if (rect.width < 2 || rect.height < 2) {
      return `热区尺寸过小 (${Math.round(rect.width)}x${Math.round(rect.height)})`;
    }
    const cx = Math.min(Math.max(rect.left + rect.width / 2, 1), window.innerWidth - 1);
    const cy = Math.min(Math.max(rect.top + rect.height / 2, 1), window.innerHeight - 1);
    if (cy < 0 || cy > window.innerHeight || cx < 0 || cx > window.innerWidth) {
      return `控件超出视口 (${Math.round(cx)}, ${Math.round(cy)})`;
    }
    const hit = document.elementFromPoint(cx, cy);
    if (!hit) return `中心点无命中节点 (${Math.round(cx)}, ${Math.round(cy)})`;
    if (hit === el || el.contains(hit) || hit.contains(el)) return null;
    // 允许 input 被关联 label 覆盖
    const labelFor = el.id ? document.querySelector(`label[for="${CSS.escape(el.id)}"]`) : null;
    if (labelFor && (hit === labelFor || labelFor.contains(hit))) return null;
    const obsTag = hit.tagName.toLowerCase();
    const obsText = (hit.getAttribute('aria-label') || (hit as HTMLElement).innerText || hit.getAttribute('data-testid') || '').replace(/\s+/g, ' ').trim().slice(0, 24);
    return `被遮挡于 (${Math.round(cx)},${Math.round(cy)}) by <${obsTag} ${obsText}>`;
  });
}

async function activateControl(target: Locator, isTouch: boolean): Promise<void> {
  if (isTouch) {
    await target.tap({ timeout: 5_000 });
  } else {
    await target.click({ timeout: 5_000 });
  }
}

async function closeNewOverlays(
  page: Page,
  beforeKeys: Set<string>,
  isTouch: boolean,
): Promise<boolean> {
  const afterKeys = await readOverlayKeys(page);
  const added = afterKeys.filter((k) => !beforeKeys.has(k));
  if (added.length === 0) return true;

  for (let attempt = 0; attempt < 3; attempt += 1) {
    await page.keyboard.press('Escape');
    await page.waitForTimeout(160);
    const left = (await readOverlayKeys(page)).filter((k) => !beforeKeys.has(k));
    if (left.length === 0) return true;
  }

  // 若 Esc 未关闭（例如某些表单弹层或移动端抽屉），尝试点击新浮层内明显的关闭按钮
  for (let round = 0; round < 3; round += 1) {
    const remainingBefore = (await readOverlayKeys(page)).filter((k) => !beforeKeys.has(k));
    if (remainingBefore.length === 0) return true;
    const topOverlay = page
      .locator('dialog[open], [role="dialog"], [role="alertdialog"], aside[aria-label], aside.vv-drawer, aside.fixed')
      .filter({ visible: true })
      .last();
    const closeBtn = topOverlay
      .getByRole('button', { name: /^(关闭|关闭助手|关闭档案|取消|我知道了)$/ })
      .first();
    if (await closeBtn.isVisible().catch(() => false)) {
      await activateControl(closeBtn, isTouch).catch(() => {});
      await page.waitForTimeout(200);
    } else {
      await page.keyboard.press('Escape');
      await page.waitForTimeout(180);
    }
  }
  const remaining = (await readOverlayKeys(page)).filter((k) => !beforeKeys.has(k));
  return remaining.length === 0;
}

function makeRecord(route: string, ctrl: ControlProvenance, status: ControlStatus, reaction: string, note = ''): ControlRecord {
  return {
    route,
    tag: ctrl.tag,
    role: ctrl.role,
    label: ctrl.label,
    text: ctrl.text,
    ariaLabel: ctrl.ariaLabel,
    title: ctrl.title,
    testId: ctrl.testId,
    heading: ctrl.heading,
    classHint: ctrl.classHint,
    href: ctrl.href,
    status,
    reaction,
    note,
  };
}

/** 递归审计新打开的弹层/菜单/抽屉中的全部实时控件（深度限制为 1，防止无限嵌套） */
async function probeNewlyOpenedOverlay(
  ctx: ProbeContext,
  parentRoute: string,
  beforeOverlayKeys: Set<string>,
  depth: number,
): Promise<string[]> {
  if (depth >= 1) return [];
  const addedKeys = (await readOverlayKeys(ctx.page)).filter((k) => !beforeOverlayKeys.has(k));
  if (addedKeys.length === 0) return [];

  for (const key of addedKeys) {
    if (ctx.seenOverlayScopes.has(key)) continue;
    // 排除全局主侧栏/抽屉自身重复递归（这些在主流程有专门入口）
    if (/aside:.*(个人档案|用户资料|助手|导航|vv-drawer|fixed)/.test(key)) continue;
    ctx.seenOverlayScopes.add(key);

    const overlayLoc = ctx.page
      .locator(OVERLAY_SELECTOR)
      .filter({ visible: true })
      .last();
    if (!(await overlayLoc.isVisible().catch(() => false))) continue;

    // 仅探测非破坏性控件；对于菜单项/关闭按钮谨慎避免破坏主视图上下文
    const subRoute = `${parentRoute} > overlay(${key.split(':').slice(2).join(':') || key})`;
    await auditScope(ctx, subRoute, overlayLoc, {
      depth: depth + 1,
      skipNavigationItems: key.includes(':menu:'),
    });
  }
  return addedKeys;
}

/** 核心实时探测引擎：枚举 -> 热区命中校验 -> 真实点击/轻触 -> 观测反应 -> 恢复现场 */
async function auditScope(
  ctx: ProbeContext,
  routeName: string,
  scope: Locator,
  options: {
    depth?: number;
    maxProbe?: number;
    restoreRoute?: () => Promise<void>;
    skipNavigationItems?: boolean;
  } = {},
): Promise<void> {
  const { page, isTouch, records, seenControls, effects } = ctx;
  const depth = options.depth ?? 0;
  const maxProbe = options.maxProbe ?? 45;

  if (depth === 0) {
    console.log(`[audit] -> ${routeName}`);
    await auditDomHealth(page, `controls:${routeName}`, { strictExternalImages: false });
    if (ctx.mobile) {
      await auditMobileLayoutHealth(page, scope, routeName, ctx.mobile);
    }
  }

  const stampPrefix = `p${depth}t${Date.now().toString(36)}`;
  const rawControls = await enumerateLiveControls(scope, routeName, stampPrefix);

  // 先探测普通非切换控件，再探测未激活页签/单选，最后探测已激活页签与关闭/返回控件
  const ordered = [...rawControls].sort((a, b) => {
    const rank = (c: ControlProvenance) => {
      if (c.isCloser) return 4;
      if (c.isTabLike && c.alreadySelected) return 3;
      if (c.isTabLike) return 2;
      return 1;
    };
    return rank(a) - rank(b);
  });

  let probedCount = 0;

  try {
    for (const ctrl of ordered) {
      if (probedCount >= maxProbe) break;
      if (ctrl.isDisabled) continue;
      if (seenControls.has(ctrl.dedupeKey)) continue;

      const target = page.locator(`[data-tp-probe="${ctrl.domId}"]`).first();
      if ((await target.count()) === 0) continue;
      if (!(await target.isVisible().catch(() => false))) continue;
      // 若前序兄弟控件交互导致本控件动态变为 disabled（如表单取消勾选后「保存」置灰），安全跳过而非误报超时
      if (!(await target.isEnabled().catch(() => false))) continue;

      // 安全保护：破坏性动作与外部链接仅校验可见、启用、无遮挡及有效热区，不执行不可逆删除/封禁/离站
      if (ctrl.isDestructive || ctrl.isExternal || (options.skipNavigationItems && ctrl.role === 'menuitem')) {
        const hitErr = await hitTestControl(target).catch((e) => String(e));
        seenControls.add(ctrl.dedupeKey);
        if (hitErr) {
          records.push(makeRecord(routeName, ctrl, 'ERROR', '', hitErr));
          ctx.mobile?.record('tap', routeName, ctrl.label, 'FAIL', hitErr);
        } else {
          const reason = ctrl.isDestructive
            ? 'guard:destructive'
            : ctrl.isExternal
              ? `guard:external${ctrl.href ? `(${ctrl.href.slice(0, 28)})` : ''}`
              : 'guard:menu-nav';
          records.push(makeRecord(routeName, ctrl, 'GUARDED', reason, '已校验可见可点且无遮挡（安全保护跳过实际执行）'));
        }
        probedCount += 1;
        continue;
      }

      // 延迟类关闭/返回按钮若在深度 0 作用域内，直接跳过以避免打断当前路由的后续探测（主流程退出时会实测关闭）
      if (depth === 0 && ctrl.isCloser) {
        const hitErr = await hitTestControl(target).catch((e) => String(e));
        seenControls.add(ctrl.dedupeKey);
        if (hitErr) {
          records.push(makeRecord(routeName, ctrl, 'ERROR', '', hitErr));
          ctx.mobile?.record('tap', routeName, ctrl.label, 'FAIL', hitErr);
        } else {
          records.push(makeRecord(routeName, ctrl, 'PASS', 'ready:closer-verified', '热区可用，退出阶段实测关闭'));
        }
        probedCount += 1;
        continue;
      }

      // 若点击的是本来已选中的 tab/radio/aria-current/单选组激活项，或位于首页时点击顶栏首页 Logo，排序在未选中兄弟之后
      if (
        depth === 0 &&
        ctrl.testId === 'nav-item-home' &&
        (await page.locator('main[aria-label="首页"]:not(.hidden)').isVisible().catch(() => false))
      ) {
        // 延迟到离开首页后由真实 navigateToPage(page, 'home') 实测验证；此处先校验热区可用
        const hitErr = await hitTestControl(target).catch((e) => String(e));
        seenControls.add(ctrl.dedupeKey);
        records.push(
          hitErr
            ? makeRecord(routeName, ctrl, 'ERROR', '', hitErr)
            : makeRecord(routeName, ctrl, 'PASS', 'ready:already-home', '当前已在首页；将在跨页返回首页阶段实测导航'),
        );
        probedCount += 1;
        continue;
      }

      seenControls.add(ctrl.dedupeKey);
      probedCount += 1;

      const hitErr = await hitTestControl(target).catch((e) => String(e));
      if (hitErr) {
        records.push(makeRecord(routeName, ctrl, 'ERROR', '', hitErr));
        ctx.mobile?.record('tap', routeName, ctrl.label, 'FAIL', hitErr);
        continue;
      }

      await resetMutationCounter(page);
      const before = await captureSnapshot(page, ctrl.domId);
      const beforeOverlaySet = new Set(before.overlayKeys);
      const clickTs = Date.now();
      let reactionList: string[] = [];

      try {
        if (ctrl.isSelect) {
          const opts = await target.evaluate((el) => {
            const s = el as HTMLSelectElement;
            return {
              current: s.value,
              values: Array.from(s.options)
                .filter((o) => !o.disabled)
                .map((o) => o.value),
            };
          });
          const nextVal = opts.values.find((v) => v !== opts.current);
          if (!nextVal) {
            records.push(makeRecord(routeName, ctrl, 'GUARDED', 'guard:single-option', '下拉框仅 1 个可选值'));
            ctx.mobile?.record('value_change', routeName, ctrl.label, 'SKIP', 'single-option select');
            continue;
          }
          await target.selectOption(nextVal, { timeout: 4_000 });
          await page.waitForTimeout(180);
          const after = await captureSnapshot(page, ctrl.domId);
          reactionList = diffReaction(before, after, effects, clickTs);
          ctx.mobile?.record(
            'value_change',
            routeName,
            ctrl.label,
            reactionList.length > 0 ? 'PASS' : 'FAIL',
            `select ${opts.current}->${nextVal}: ${reactionList.slice(0, 2).join(', ') || 'no-reaction'}`,
          );
          // 还原原选项，避免污染后续页面
          await target.selectOption(opts.current, { timeout: 4_000 }).catch(() => {});
          await page.waitForTimeout(120);
        } else {
          // 对已经处于选中态的 tab/radio，先记录当前状态并实测点击（若兄弟可切换则前序循环已切换过）
          await activateControl(target, isTouch);

          // 轮询最长 550ms，一旦捕捉到真实反应即刻返回（快且稳）
          let after = await captureSnapshot(page, ctrl.domId);
          reactionList = diffReaction(before, after, effects, clickTs);
          const deadline = Date.now() + 550;
          while (reactionList.length === 0 && Date.now() < deadline) {
            await page.waitForTimeout(55);
            after = await captureSnapshot(page, ctrl.domId);
            reactionList = diffReaction(before, after, effects, clickTs);
          }

          // 判断是否打开了全新弹层/菜单/对话框；若是（含异步挂载的 drawer/dialog），等待动画落稳后自动递归探测并关闭，杜绝泄漏阻塞后续导航
          if (reactionList.some((r) => /\+aside|\+dialog|overlay\+|\/api\/users\//.test(r))) {
            await page.waitForTimeout(320);
          }
          const addedOverlays = await probeNewlyOpenedOverlay(ctx, routeName, beforeOverlaySet, depth);
          const remainingNew = (await readOverlayKeys(page)).filter((k) => !beforeOverlaySet.has(k));
          if (addedOverlays.length > 0 || remainingNew.length > 0) {
            const closedOk = await closeNewOverlays(page, beforeOverlaySet, isTouch);
            const ovNames = (addedOverlays.length > 0 ? addedOverlays : remainingNew).join(', ');
            ctx.mobile?.record(
              'overlay_lifecycle',
              routeName,
              `${ctrl.label} -> ${ovNames}`,
              closedOk ? 'PASS' : 'FAIL',
              closedOk ? 'opened, shallow-audited & cleanly closed' : 'overlay failed to close',
            );
            if (!closedOk) {
              records.push(
                makeRecord(
                  routeName,
                  ctrl,
                  'ERROR',
                  reactionList.join(', '),
                  `点击后弹层 ${ovNames} 无法通过 Esc/关闭按钮退出`,
                ),
              );
              continue;
            }
          } else if (reactionList.some((r) => /\+aside|\/api\/users\//.test(r))) {
            await closeProfile(page, 'escape').catch(() => {});
            await closeAssistant(page, 'escape').catch(() => {});
          }

          // 对布尔开关/复选框及独立 aria-pressed 切换按钮（非单选组）还原原状态
          const afterTarget = after.target;
          const isIndependentPressedToggle =
            ctrl.isPressedToggle &&
            before.target &&
            afterTarget &&
            before.target.ariaPressed !== afterTarget.ariaPressed &&
            before.target.siblingPressedSig === afterTarget.siblingPressedSig;

          if (ctrl.isSwitch || ctrl.isCheckbox || isIndependentPressedToggle) {
            const stateChanged =
              before.target &&
              afterTarget &&
              (before.target.ariaChecked !== afterTarget.ariaChecked ||
                before.target.checked !== afterTarget.checked ||
                before.target.ariaPressed !== afterTarget.ariaPressed);
            ctx.mobile?.record(
              'value_change',
              routeName,
              ctrl.label,
              stateChanged ? 'PASS' : 'FAIL',
              `toggle(${ctrl.role}) changed=${Boolean(stateChanged)}`,
            );
            if (stateChanged && (await target.isVisible().catch(() => false))) {
              await activateControl(target, isTouch).catch(() => {});
              await page.waitForTimeout(160);
            }
          }

          // 若本次点击导致主视图跳转离开，恢复到当前作用域继续探测剩余控件
          if (
            depth === 0 &&
            options.restoreRoute &&
            (after.mainLabel !== before.mainLabel || after.url !== before.url)
          ) {
            await options.restoreRoute().catch(() => {});
            await page.waitForTimeout(200);
          }

          // 若深层 overlay 里点击关闭按钮导致自身消失，则提前结束该弹层循环
          if (depth > 0 && !(await scope.isVisible().catch(() => false))) {
            records.push(makeRecord(routeName, ctrl, 'PASS', reactionList.join(', ') || 'overlay:closed'));
            break;
          }

          // 若点击的是本来已选中的 tab/radio/aria-current/单选组激活项，且它未触发额外刷新，允许记录为已选中状态（前提是已验证热区可用）
          if (reactionList.length === 0 && ctrl.alreadySelected) {
            reactionList = ['already-selected'];
          }
        }

        if (reactionList.length > 0) {
          records.push(makeRecord(routeName, ctrl, 'PASS', reactionList.slice(0, 3).join(', ')));
          ctx.mobile?.record('tap', routeName, ctrl.label, 'PASS', reactionList.slice(0, 2).join(', '));
        } else {
          records.push(
            makeRecord(
              routeName,
              ctrl,
              'DEAD',
              'none',
              '点击/轻触后 550ms 内零可观测反应（无 DOM 变动/无状态切换/无路由或浮层变化/无网络请求/无滚动或剪贴板反馈）',
            ),
          );
          ctx.mobile?.record('tap', routeName, ctrl.label, 'FAIL', 'dead control: no observable reaction');
        }
      } catch (err) {
        const msg = err instanceof Error ? err.message.split('\n')[0] : String(err);
        records.push(makeRecord(routeName, ctrl, 'ERROR', '', `交互异常: ${msg.slice(0, 120)}`));
        ctx.mobile?.record('tap', routeName, ctrl.label, 'FAIL', msg.slice(0, 120));
        // 尝试收起意外弹层保持后续流程畅通
        await closeNewOverlays(page, beforeOverlaySet, isTouch).catch(() => {});
        if (depth === 0 && options.restoreRoute) {
          await options.restoreRoute().catch(() => {});
        }
      }
    }
  } finally {
    if (depth === 0) {
      await clearProbeStamps(page).catch(() => {});
    }
  }
}

/** 动态枚举并逐一点击一组可见子标签/分段切换（零硬编码标签名） */
async function probeDynamicSubTabs(
  ctx: ProbeContext,
  baseRoute: string,
  container: Locator,
  tabSelector: string,
  maxTabs = 8,
): Promise<void> {
  const count = await container.locator(tabSelector).count();
  const labels: string[] = [];
  for (let i = 0; i < Math.min(count, maxTabs); i += 1) {
    const el = container.locator(tabSelector).nth(i);
    if (!(await el.isVisible().catch(() => false))) continue;
    const label = ((await el.getAttribute('aria-label')) || (await el.innerText()) || `tab-${i}`)
      .replace(/\s+/g, ' ')
      .trim()
      .slice(0, 24);
    if (label && !labels.includes(label)) labels.push(label);
  }
  for (const label of labels) {
    await closeAnyQuiet(ctx.page);
    const tab = container
      .locator(tabSelector)
      .filter({ hasText: label })
      .first();
    const target = (await tab.isVisible().catch(() => false))
      ? tab
      : container.locator(`${tabSelector}[aria-label="${label.replace(/"/g, '\\"')}"]`).first();
    if (!(await target.isVisible().catch(() => false))) continue;
    await navTap(target, ctx.isTouch);
    await ctx.page.waitForTimeout(220);
    // 若切换页签时触发「放弃未保存的规则修改？」等确认框，安全点「放弃并切换」以便继续审计后续页签
    const discardBtn = ctx.page.locator('dialog[open]').getByRole('button', { name: /放弃并切换/ }).first();
    if (await discardBtn.isVisible().catch(() => false)) {
      await navTap(discardBtn, ctx.isTouch);
      await ctx.page.waitForTimeout(220);
    }
    await auditScope(ctx, `${baseRoute} / ${label}`, container, { maxProbe: 32 });
    await closeAnyQuiet(ctx.page);
  }
}

function buildMarkdownReport(
  projectName: string,
  isTouch: boolean,
  viewport: { width: number; height: number } | null,
  records: ControlRecord[],
  durationMs: number,
): string {
  const total = records.length;
  const passCount = records.filter((r) => r.status === 'PASS').length;
  const guardedCount = records.filter((r) => r.status === 'GUARDED').length;
  const deadCount = records.filter((r) => r.status === 'DEAD').length;
  const errorCount = records.filter((r) => r.status === 'ERROR').length;
  const healthyPct = total > 0 ? (((passCount + guardedCount) / total) * 100).toFixed(2) : '0.00';

  const byRoute = new Map<string, ControlRecord[]>();
  for (const r of records) {
    const arr = byRoute.get(r.route) || [];
    arr.push(r);
    byRoute.set(r.route, arr);
  }

  const lines: string[] = [
    `# 全应用实时交互控件覆盖率审计报告（${projectName}）`,
    '',
    `- **项目**: \`${projectName}\` (${isTouch ? 'Touch / Mobile' : 'Mouse / Desktop'}, ${viewport ? `${viewport.width}x${viewport.height}` : 'default'})`,
    `- **执行耗时**: ${(durationMs / 1000).toFixed(2)}s`,
    `- **去重后实时发现控件总数**: **${total}**`,
    `- **PASS（真实点击有反应）**: **${passCount}**`,
    `- **GUARDED（安全保护跳过执行，已验可见可点）**: **${guardedCount}**`,
    `- **DEAD（死控件，零反应）**: **${deadCount}**`,
    `- **ERROR（异常/被遮挡/弹层卡死）**: **${errorCount}**`,
    `- **健康通过率**: **${healthyPct}%**`,
    '',
  ];

  const bad = records.filter((r) => r.status === 'DEAD' || r.status === 'ERROR');
  if (bad.length > 0) {
    lines.push('## DEAD / ERROR 控件精确溯源清单');
    lines.push('');
    lines.push('| 状态 | 路由 / 页签面包屑 | Tag+Role | Text / aria-label / title | data-testid | 最近标题 | Class Hint | 原因 / 反应 |');
    lines.push('| --- | --- | --- | --- | --- | --- | --- | --- |');
    for (const r of bad) {
      const desc = `text="${r.text}" aria="${r.ariaLabel}" title="${r.title}"`;
      lines.push(
        `| ${r.status} | ${escapeMd(r.route)} | \`${r.tag}+${r.role}\` | ${escapeMd(desc)} | \`${escapeMd(r.testId)}\` | ${escapeMd(r.heading)} | \`${escapeMd(r.classHint)}\` | ${escapeMd(r.note || r.reaction)} |`,
      );
    }
    lines.push('');
  }

  lines.push('## 分路由统计');
  lines.push('');
  lines.push('| 路由 / 视图 | PASS | GUARDED | DEAD | ERROR | 合计 |');
  lines.push('| --- | ---: | ---: | ---: | ---: | ---: |');
  for (const [route, list] of byRoute.entries()) {
    const p = list.filter((r) => r.status === 'PASS').length;
    const g = list.filter((r) => r.status === 'GUARDED').length;
    const d = list.filter((r) => r.status === 'DEAD').length;
    const e = list.filter((r) => r.status === 'ERROR').length;
    lines.push(`| ${escapeMd(route)} | ${p} | ${g} | ${d} | ${e} | ${list.length} |`);
  }

  lines.push('');
  lines.push('## 全量实时控件明细');
  lines.push('');
  lines.push('| 状态 | 路由 | Tag+Role | 标签 | testid | 最近标题 | 反应 / 说明 |');
  lines.push('| --- | --- | --- | --- | --- | --- | --- |');
  for (const r of records) {
    lines.push(
      `| ${r.status} | ${escapeMd(r.route)} | \`${r.tag}+${r.role}\` | ${escapeMd(r.label)} | \`${escapeMd(r.testId)}\` | ${escapeMd(r.heading)} | ${escapeMd(r.note || r.reaction)} |`,
    );
  }
  lines.push('');
  return lines.join('\n');
}

test.describe('全应用实时交互控件覆盖率审计（零死控件门禁）', () => {
  let freshServer: FreshServerHandle | undefined;

  test.beforeAll(async () => {
    // 若未显式传入外部服务器 URL 且存在编译好的 tieba-prime 二进制，则启动隔离 fixture 实例，支持 desktop/mobile 独立零污染执行
    if (!process.env.TIEBA_PRIME_E2E_URL && findServerBinary()) {
      freshServer = await startFreshServer();
    }
  });

  test.afterAll(async () => {
    if (freshServer) {
      await freshServer.stop();
      freshServer = undefined;
    }
  });

  test('动态发现全路由/子标签/抽屉/弹层全部实时控件并验证真实交互反应', async ({ page }, testInfo: TestInfo) => {
    test.setTimeout(600_000);
    const start = Date.now();
    const isTouch = Boolean(testInfo.project.use.hasTouch);
    const projectName = testInfo.project.name || (isTouch ? 'mobile' : 'desktop');
    const mobileCollector = isTouch ? new MobileEventCollector() : null;
    let v8Handle: V8CoverageHandle | null = null;
    const rawV8EntryLists: RawV8CoverageEntries[] = [];
    const eventSnapshots: RuntimeEventSnapshot[] = [];
    let jsCoverage: JsCoverageSummary | null = null;
    let astInventory: UiAstInventory | null = null;
    let runtimeEventCoverage: RuntimeEventCoverageSummary | null = null;
    let frontierExhausted = false;

    if (isTouch) {
      await page.addInitScript(RUNTIME_EVENT_TRACER_INIT_SCRIPT);
    }
    await installAuditObservers(page);
    // 仅放行离线 fixture 已知的 404 桩路由（推荐流示例帖 900101、点赞示例用户 tb.1.agreeer_demo、
    // 未配置关键词吧的 404 getOrNull、盲区坏图 error 探针）；严格保持所有 HTTP 5xx、所有 HTTP 400、
    // 未知 404、未捕获 pageerror、应用 console.error 与原生弹窗零容忍门禁。
    const health = attachHealthTracker(page, {
      allowApiStatus: (status, url) =>
        status === 404 &&
        (/\/api\/(threads|archives\/threads)\/900101\b/.test(url) ||
          /\/api\/users\/tb\.1\.agreeer_demo\//.test(url) ||
          /\/api\/forums\/\d+\/keyword-config\b/.test(url)),
      allowConsoleError: (text) =>
        /^Failed to load resource: the server responded with a status of 404\b/.test(text),
    });
    const effects = attachSideEffectTracker(page);

    if (isTouch) {
      v8Handle = await startV8JsCoverage(page);
    }

    const ctx: ProbeContext = {
      page,
      isTouch,
      mobile: mobileCollector,
      records: [],
      seenControls: new Set(),
      seenOverlayScopes: new Set(),
      effects,
    };

    try {
      await waitForAppReady(page, freshServer?.url);
      const appRootUrl = freshServer?.url || page.url().split('#')[0];
      const mobile = isMobileViewport(page);

      // ===== 移动端：多级 UI 状态空间爬虫（穷尽发现不重合画面，深度 5+，零硬编码子页清单） =====
      if (mobile && mobileCollector) {
        const cfg = getStateSpaceCrawlConfig();
        console.log(
          `[crawler] start mobile state-space exploration (deepMode=${cfg.deepMode}, maxDepth=${cfg.maxDepth}, maxStates=${cfg.maxStates}, maxStatesPerSeed=${cfg.maxStatesPerSeed}, maxTimePerSeedMs=${cfg.maxTimePerSeedMs}, maxControlsPerState=${cfg.maxControlsPerState}, maxRepeat=${cfg.maxRepeatSamples})`,
        );
        const crawler = new UiStateSpaceCrawler(page, mobileCollector, ctx.records, cfg);

        // 先探测移动端全局外壳（顶栏 + 底栏），独立记录控件健康度
        const mobileTopbar = page.locator('header').filter({ visible: true }).first();
        if (await mobileTopbar.isVisible().catch(() => false)) {
          await auditScope(ctx, 'shell / mobile-topbar', mobileTopbar, {
            restoreRoute: async () => {
              await closeAnyQuiet(page);
              await navigateToPage(page, 'home');
            },
          });
        }
        await closeAnyQuiet(page);
        const bottomNav = page.locator(SELECTORS.mobileBottomNav);
        if (await bottomNav.isVisible().catch(() => false)) {
          await auditScope(ctx, 'shell / mobile-bottom-nav', bottomNav, {
            restoreRoute: async () => {
              await closeAnyQuiet(page);
              await navigateToPage(page, 'home');
            },
          });
        }

        const ensureAppAlive = async (reason: string): Promise<void> => {
          const curUrl = page.url();
          const mainCount = await page.locator('main:not(.hidden)').count().catch(() => 0);
          if (mainCount > 0 && curUrl.startsWith('http')) return;
          const bodySnippet = await page
            .evaluate(() => (document.body?.innerText || '').replace(/\s+/g, ' ').trim().slice(0, 120))
            .catch(() => '');
          console.log(`[recover] empty/blank DOM (${reason}) url=${curUrl} body="${bodySnippet}"`);
          const targetUrl = appRootUrl && appRootUrl.startsWith('http') ? appRootUrl : curUrl.split('#')[0];
          if (targetUrl && targetUrl.startsWith('http')) {
            await page.goto(targetUrl, { waitUntil: 'domcontentloaded', timeout: 15_000 }).catch(() => {});
            await waitForAppReady(page, targetUrl).catch(() => {});
          }
        };

        const resetToMobileRoot = async (): Promise<void> => {
          await closeAnyQuiet(page);
          await ensureAppAlive('resetToMobileRoot');
          const bottomNavEl = page.locator(SELECTORS.mobileBottomNav);
          for (let step = 0; step < 5; step += 1) {
            const hasOverlay = await page
              .locator('dialog[open], [role="dialog"], [role="alertdialog"], [role="menu"]')
              .filter({ visible: true })
              .count()
              .catch(() => 0);
            if (hasOverlay === 0 && (await bottomNavEl.isVisible().catch(() => false))) return;
            await page.keyboard.press('Escape').catch(() => {});
            await page.waitForTimeout(100);
            const closeBtn = page
              .locator('dialog[open], [role="dialog"], [role="alertdialog"]')
              .filter({ visible: true })
              .last()
              .locator('button[aria-label*="关闭"], button:has-text("关闭"), button:has-text("取消"), button:has-text("我知道了")')
              .first();
            if (await closeBtn.isVisible().catch(() => false)) {
              await closeBtn.click({ force: true, timeout: 1_500 }).catch(() => {});
              await page.waitForTimeout(120);
            }
            const backBtn = page
              .locator('header:visible button[aria-label*="返回"], main:not(.hidden) button[aria-label*="返回"], button[data-testid="settings-mobile-back"]:visible')
              .first();
            if (!(await bottomNavEl.isVisible().catch(() => false)) && (await backBtn.isVisible().catch(() => false))) {
              await backBtn.click({ force: true, timeout: 1_500 }).catch(() => {});
              await page.waitForTimeout(140);
            }
          }
          await ensureAppAlive('resetToMobileRoot:after');
        };

        const goMobileTab = async (tab: 'home' | 'forums' | 'messages' | 'mine', expectedAria: string): Promise<boolean> => {
          await resetToMobileRoot();
          const targetMain = page.locator(`main[aria-label="${expectedAria}"]:not(.hidden)`).first();
          if (await targetMain.isVisible().catch(() => false)) return true;

          // 优先直接点击可见的 mobile-bottom-nav 按钮（避免误命中隐藏桌面侧栏的 nav-item-*）
          const bottomNavLoc = page.locator(SELECTORS.mobileBottomNav);
          const navVisible = await bottomNavLoc.isVisible().catch(() => false);
          const mobileNavBtn = bottomNavLoc
            .getByTestId(`nav-item-${tab}`)
            .or(bottomNavLoc.getByTestId(`mobile-nav-${tab}`))
            .first();
          const btnVisible = await mobileNavBtn.isVisible().catch(() => false);
          if (btnVisible) {
            await mobileNavBtn.click({ force: true, timeout: 2_500 }).catch(() => {});
            const ok = await targetMain
              .waitFor({ state: 'visible', timeout: 2_500 })
              .then(() => true)
              .catch(() => false);
            if (ok) return true;
          }

          await navigateToPage(page, tab).catch(() => {});
          const finalOk = await targetMain
            .waitFor({ state: 'visible', timeout: 2_500 })
            .then(() => true)
            .catch(() => false);
          if (!finalOk) {
            const visibleMains = await page.locator('main:not(.hidden)').evaluateAll((els) => els.map((e) => e.getAttribute('aria-label') || '?')).catch(() => []);
            const openDlgs = await page.locator('dialog[open], [role="dialog"], [role="alertdialog"]').filter({ visible: true }).count().catch(() => -1);
            console.log(`[goMobileTab FAIL] tab=${tab} expected=${expectedAria} navVisible=${navVisible} btnVisible=${btnVisible} openDlgs=${openDlgs} visibleMains=${JSON.stringify(visibleMains)}`);
          }
          return finalOk;
        };

        const enterFirstForumMobile = async (preferMod = false): Promise<boolean> => {
          const ok = await goMobileTab('forums', '进吧');
          if (!ok) {
            console.log('[enterFirstForumMobile] goMobileTab(forums) failed');
            return false;
          }
          const grid = page.locator('[data-testid="home-forums-grid"]').first();
          const hasGrid = await grid
            .waitFor({ state: 'visible', timeout: 5_000 })
            .then(() => true)
            .catch(() => false);
          if (!hasGrid) {
            console.log('[enterFirstForumMobile] home-forums-grid not visible within 5s');
            return false;
          }
          const modBtn = grid
            .locator('button')
            .filter({ has: page.locator('[aria-label="管辖贴吧"]') })
            .first();
          let btn =
            preferMod && (await modBtn.isVisible().catch(() => false))
              ? modBtn
              : grid.locator('button').first();
          const hasForumCard = await btn
            .waitFor({ state: 'visible', timeout: 3_000 })
            .then(() => true)
            .catch(() => false);
          if (!hasForumCard) {
            console.log('[enterFirstForumMobile] no forum card visible inside home-forums-grid');
            return false;
          }
          await navTap(btn, isTouch);
          let entered = await page
            .locator('[data-testid="forum-section-bar"], main[aria-label*="吧"]:not(.hidden)')
            .first()
            .waitFor({ state: 'visible', timeout: 5_000 })
            .then(() => true)
            .catch(() => false);
          if (preferMod && entered) {
            const tabCount = await page
              .locator('main:not(.hidden) [data-testid="forum-section-bar"] [role="radio"], main:not(.hidden) [data-testid="forum-section-bar"] button')
              .count()
              .catch(() => 0);
            if (tabCount < 3) {
              // Fallback: scan up to 4 cards to find a moderated forum with full mod tabs
              const totalCards = await grid.locator('button').count().catch(() => 0);
              for (let idx = 1; idx < Math.min(totalCards, 4); idx += 1) {
                await goMobileTab('forums', '进吧').catch(() => false);
                const g2 = page.locator('[data-testid="home-forums-grid"]').first();
                const cand = g2.locator('button').nth(idx);
                if (!(await cand.isVisible().catch(() => false))) continue;
                await navTap(cand, isTouch);
                await page.waitForTimeout(300);
                const tc2 = await page
                  .locator('main:not(.hidden) [data-testid="forum-section-bar"] [role="radio"], main:not(.hidden) [data-testid="forum-section-bar"] button')
                  .count()
                  .catch(() => 0);
                if (tc2 >= 3) break;
              }
            }
          }
          if (!entered) {
            console.log('[enterFirstForumMobile] forum view did not appear within 5s');
          }
          return entered;
        };

        const enterFirstThreadMobile = async (): Promise<boolean> => {
          const ok = await enterFirstForumMobile(false);
          if (!ok) return false;
          await page.waitForTimeout(300);
          const forumMain = page.locator(SELECTORS.activeMain).first();
          const tBtn = forumMain
            .locator('article h3 [role="button"], article h3 button, article a[href], [data-testid^="thread-"] button, article button')
            .filter({ hasNotText: /查看.*档案|点赞|回复|分享|更多|管理|关注|签到/ })
            .first();
          const hasThread = await tBtn
            .waitFor({ state: 'visible', timeout: 4_500 })
            .then(() => true)
            .catch(() => false);
          if (!hasThread) {
            console.log('[enterFirstThreadMobile] no thread button visible within 4.5s');
            return false;
          }
          await navTap(tBtn, isTouch);
          return page
            .locator('article[data-pid], [data-testid="thread-quick-reply-bar"]')
            .first()
            .waitFor({ state: 'visible', timeout: 5_000 })
            .then(() => true)
            .catch(() => false);
        };

        const seeds: Array<{ label: string; open: () => Promise<boolean> }> = [
          {
            label: 'Home',
            open: async () => goMobileTab('home', '首页'),
          },
          {
            label: 'HotTopic',
            open: async () => {
              await goMobileTab('home', '首页');
              const hotTab = page.getByTestId('home-tab-hot').first();
              if (!(await hotTab.isVisible().catch(() => false))) return false;
              await navTap(hotTab, isTouch);
              await page.waitForTimeout(250);
              const hotMain = page.locator(SELECTORS.activeMain).first();
              const topicBtn = hotMain.locator('[data-testid*="topic-"], li button, article button').first();
              if (await topicBtn.isVisible().catch(() => false)) {
                await navTap(topicBtn, isTouch);
                await page.locator('[data-testid="hot-topic-view"]').waitFor({ state: 'visible', timeout: 3_000 }).catch(() => {});
              }
              return true;
            },
          },
          {
            label: 'Forums',
            open: async () => goMobileTab('forums', '进吧'),
          },
          {
            label: 'ForumModTabs',
            open: async () => enterFirstForumMobile(true),
          },
          {
            label: 'Thread',
            open: async () => enterFirstThreadMobile(),
          },
          {
            label: 'Search',
            open: async () => {
              await goMobileTab('home', '首页');
              const btn = page.getByTestId('mobile-search-btn').first();
              if (!(await btn.isVisible().catch(() => false))) return false;
              await navTap(btn, isTouch);
              return page
                .locator('main[aria-label="搜索"]')
                .waitFor({ state: 'visible', timeout: 3_500 })
                .then(() => true)
                .catch(() => false);
            },
          },
          {
            label: 'Messages',
            open: async () => goMobileTab('messages', '消息'),
          },
          {
            label: 'Mine',
            open: async () => goMobileTab('mine', '我的'),
          },
          {
            label: 'Bookmarks',
            open: async () => {
              await goMobileTab('mine', '我的');
              const btn = page.getByTestId('mine-open-bookmarks').first();
              if (!(await btn.isVisible().catch(() => false))) return false;
              await navTap(btn, isTouch);
              return page
                .locator('main[aria-label*="收藏"]')
                .first()
                .waitFor({ state: 'visible', timeout: 3_500 })
                .then(() => true)
                .catch(() => false);
            },
          },
          {
            label: 'History',
            open: async () => {
              await goMobileTab('mine', '我的');
              const btn = page.getByTestId('mine-open-history').first();
              if (!(await btn.isVisible().catch(() => false))) return false;
              await navTap(btn, isTouch);
              return page
                .locator('main[aria-label*="历史"]')
                .first()
                .waitFor({ state: 'visible', timeout: 3_500 })
                .then(() => true)
                .catch(() => false);
            },
          },
          {
            label: 'ModHub',
            open: async () => {
              await goMobileTab('mine', '我的');
              const btn = page.getByTestId('mine-open-modhub').first();
              if (!(await btn.isVisible().catch(() => false))) return false;
              await navTap(btn, isTouch);
              return page
                .locator('main[aria-label="吧务工作台"]')
                .waitFor({ state: 'visible', timeout: 3_500 })
                .then(() => true)
                .catch(() => false);
            },
          },
          {
            label: 'Inbox',
            open: async () => {
              await resetToMobileRoot();
              return Boolean(await navigateToPage(page, 'inbox').catch(() => null));
            },
          },
          {
            label: 'Rules',
            open: async () => {
              await resetToMobileRoot();
              return Boolean(await navigateToPage(page, 'rules').catch(() => null));
            },
          },
          {
            label: 'RulesAdvanced',
            open: async () => {
              await resetToMobileRoot();
              const rulesMain = await navigateToPage(page, 'rules').catch(() => null);
              if (!rulesMain) return false;
              const advBtn = rulesMain
                .locator('[data-testid="open-rules-advanced"]')
                .or(rulesMain.getByRole('button', { name: /高级编辑|高级规则|规则编辑|词库|策略方案/ }))
                .first();
              if (!(await advBtn.isVisible().catch(() => false))) return false;
              await navTap(advBtn, isTouch);
              await page.waitForTimeout(320);
              return true;
            },
          },
          {
            label: 'Batch',
            open: async () => {
              await resetToMobileRoot();
              return Boolean(await navigateToPage(page, 'batch').catch(() => null));
            },
          },
          {
            label: 'Settings',
            open: async () => {
              await goMobileTab('mine', '我的');
              const btn = page.getByTestId('mine-open-settings').first();
              if (!(await btn.isVisible().catch(() => false))) return false;
              await navTap(btn, isTouch);
              await page.waitForTimeout(300);
              const bk = page.getByTestId('settings-mobile-back');
              if (await bk.isVisible().catch(() => false)) {
                await navTap(bk, isTouch);
                await page.waitForTimeout(200);
              }
              return page
                .locator('main[aria-label="设置"]:not(.hidden)')
                .isVisible()
                .catch(() => false);
            },
          },
          {
            label: 'AssistantDrawer',
            open: async () => {
              await goMobileTab('home', '首页');
              const drawer = await openAssistant(page).catch(() => null);
              return Boolean(drawer);
            },
          },
          {
            label: 'CommandPalette',
            open: async () => {
              await goMobileTab('home', '首页');
              const palette = await openPalette(page).catch(() => null);
              return Boolean(palette);
            },
          },
        ];

        let allSeedsCompleted = true;
        for (const seed of seeds) {
          if (!crawler.canExploreMore) {
            allSeedsCompleted = false;
            console.log(`[seed] budget exhausted before ${seed.label}`);
            break;
          }
          await ensureAppAlive(`before:${seed.label}`);
          const ok = await seed.open().catch((err) => {
            console.log(`[seed] error ${seed.label}: ${err instanceof Error ? err.message : String(err)}`);
            return false;
          });
          if (!ok) {
            console.log(`[seed] skip ${seed.label}`);
            continue;
          }
          await page.waitForTimeout(150);
          crawler.beginSeed(seed.open);
          const beforeHash = (await computeUiStateFingerprint(page)).hash;
          await crawler.exploreState(0, [seed.label], async () => {
            await seed.open().catch(() => false);
            await page.waitForTimeout(130);
          });
          // 若是 ForumModTabs 入口，绕过 landing hash 去重，直接查询 [data-testid="forum-section-bar"] 逐一进入每个贴吧管理页签（关键词/申诉/日志/更多管理）
          if (seed.label === 'ForumModTabs') {
            await seed.open().catch(() => false);
            await page.waitForTimeout(240);
            const bar = page
              .locator('main:not(.hidden) [data-testid="forum-section-bar"], main:not(.hidden) [role="radiogroup"], main:not(.hidden) [role="tablist"]')
              .first();
            if (await bar.isVisible().catch(() => false)) {
              const tabLoc = bar.locator('[role="radio"], [role="tab"], button');
              const tc = await tabLoc.count();
              const tabNames: string[] = [];
              for (let i = 0; i < Math.min(tc, 12); i += 1) {
                if (!(await tabLoc.nth(i).isVisible().catch(() => false))) continue;
                const nm = (await tabLoc.nth(i).innerText().catch(() => '')).replace(/\s+/g, ' ').trim();
                if (nm && !tabNames.includes(nm)) tabNames.push(nm);
              }
              for (const nm of tabNames) {
                if (!crawler.canExploreMore) break;
                const curBar = page
                  .locator('main:not(.hidden) [data-testid="forum-section-bar"]')
                  .first();
                if (!(await curBar.isVisible().catch(() => false))) {
                  await seed.open().catch(() => false);
                  await page.waitForTimeout(200);
                }
                const t = page
                  .locator('main:not(.hidden) [data-testid="forum-section-bar"] [role="radio"], main:not(.hidden) [data-testid="forum-section-bar"] button, main:not(.hidden) [role="tablist"] [role="tab"]')
                  .filter({ hasText: nm })
                  .first();
                if (!(await t.isVisible().catch(() => false))) continue;
                await navTap(t, isTouch);
                await page.waitForTimeout(300);
                crawler.beginSeed(async () => {
                  await seed.open().catch(() => false);
                  const retryT = page
                    .locator('main:not(.hidden) [data-testid="forum-section-bar"] [role="radio"], main:not(.hidden) [data-testid="forum-section-bar"] button, main:not(.hidden) [role="tablist"] [role="tab"]')
                    .filter({ hasText: nm })
                    .first();
                  if (await retryT.isVisible().catch(() => false)) {
                    await navTap(retryT, isTouch);
                    await page.waitForTimeout(240);
                    return true;
                  }
                  return false;
                });
                await crawler.exploreState(1, ['ForumModTabs', nm]);
              }
            }
          }
          // 若是 Settings 入口，确保从顶层清单分别进入每个设置分类子页，让爬虫动态发现模型管理与账号清理弹层
          if (seed.label === 'Settings' && crawler.canExploreMore) {
            const settingsMain = page.locator('main[aria-label="设置"]:not(.hidden)').first();
            const catEntries = await settingsMain
              .evaluate((root) => {
                const out: Array<{ testId: string; label: string }> = [];
                const seen = new Set<string>();
                for (const b of Array.from(root.querySelectorAll('button:not([data-testid="settings-mobile-back"])'))) {
                  const h = b as HTMLElement;
                  const cs = window.getComputedStyle(h);
                  if (cs.display === 'none' || cs.visibility === 'hidden') continue;
                  const testId = (b.getAttribute('data-testid') || '').trim();
                  const label = (h.innerText || '').replace(/\s+/g, ' ').trim().split('\n')[0]?.slice(0, 20) || testId;
                  const key = testId || label;
                  if (!key || seen.has(key)) continue;
                  seen.add(key);
                  out.push({ testId, label });
                }
                return out;
              })
              .catch(() => []);
            for (const ce of catEntries) {
              if (!crawler.canExploreMore) break;
              await seed.open().catch(() => false);
              const item = ce.testId
                ? settingsMain.getByTestId(ce.testId).first()
                : settingsMain.getByRole('button', { name: ce.label }).first();
              if (!(await item.isVisible().catch(() => false))) continue;
              await navTap(item, isTouch);
              await page.waitForTimeout(260);
              crawler.beginSeed(async () => {
                await seed.open().catch(() => false);
                const rItem = ce.testId
                  ? settingsMain.getByTestId(ce.testId).first()
                  : settingsMain.getByRole('button', { name: ce.label }).first();
                if (await rItem.isVisible().catch(() => false)) {
                  await navTap(rItem, isTouch);
                  await page.waitForTimeout(220);
                  return true;
                }
                return false;
              });
              await crawler.exploreState(1, ['Settings', ce.label]);
              // On 账号管理, explicitly probe cleanup dialog trigger if present
              if (/账号/.test(ce.label) && crawler.canExploreMore) {
                const cleanupBtn = settingsMain
                  .locator('button, [role="button"]')
                  .filter({ hasText: /清理|注销账号|释放空间|清理缓存/ })
                  .first();
                if (await cleanupBtn.isVisible().catch(() => false)) {
                  await navTap(cleanupBtn, isTouch);
                  await page.waitForTimeout(280);
                  await crawler.exploreState(2, ['Settings', ce.label, 'AccountCleanupModal']);
                  await closeAnyQuiet(page);
                }
              }
            }
          }
          // 若是 Search 入口，额外填充关键字后探索搜索结果状态分支
          if (seed.label === 'Search' && crawler.canExploreMore) {
            const searchInput = page
              .locator('main[aria-label="搜索"] input[type="search"], main[aria-label="搜索"] input[type="text"]')
              .first();
            if (await searchInput.isVisible().catch(() => false)) {
              await searchInput.fill('老街').catch(() => {});
              await searchInput.press('Enter').catch(() => {});
              await page.waitForTimeout(260);
              const afterHash = (await computeUiStateFingerprint(page)).hash;
              if (afterHash !== beforeHash) {
                await crawler.exploreState(1, ['Search', 'query:老街'], async () => {
                  await seed.open().catch(() => false);
                  const inp = page
                    .locator('main[aria-label="搜索"] input[type="search"], main[aria-label="搜索"] input[type="text"]')
                    .first();
                  if (await inp.isVisible().catch(() => false)) {
                    await inp.fill('老街').catch(() => {});
                    await inp.press('Enter').catch(() => {});
                    await page.waitForTimeout(200);
                  }
                });
              }
            }
          }
          // 若是 Bookmarks 入口，额外切到「离线存档」子标签以覆盖 OfflineArchivesPane
          if (seed.label === 'Bookmarks' && crawler.canExploreMore) {
            const archivesTab = page.getByRole('tab', { name: /离线存档/ }).or(page.getByRole('radio', { name: /离线存档/ })).or(page.getByRole('button', { name: /离线存档/ })).first();
            if (await archivesTab.isVisible().catch(() => false)) {
              await navTap(archivesTab, isTouch);
              await page.waitForTimeout(220);
              await crawler.exploreState(1, ['Bookmarks', 'OfflineArchives'], async () => {
                await seed.open().catch(() => false);
                const t = page.getByRole('tab', { name: /离线存档/ }).or(page.getByRole('radio', { name: /离线存档/ })).or(page.getByRole('button', { name: /离线存档/ })).first();
                if (await t.isVisible().catch(() => false)) await navTap(t, isTouch);
              });
            }
          }
          // 若是 Inbox / ModHub 入口，直接点击列表项触发 InspectItemModal 及 SweepDialog（若存在）
          if ((seed.label === 'Inbox' || seed.label === 'ModHub') && crawler.canExploreMore) {
            const inspectTrigger = page
              .locator('main:not(.hidden) button, main:not(.hidden) [role="button"]')
              .filter({ hasText: /查看|详情|审查|检视/ })
              .first();
            if (await inspectTrigger.isVisible().catch(() => false)) {
              await navTap(inspectTrigger, isTouch);
              await page.waitForTimeout(260);
              await crawler.exploreState(1, [seed.label, 'InspectItemModal'], async () => {
                await seed.open().catch(() => false);
              });
              await closeAnyQuiet(page);
            }
            const sweepTrigger = page
              .locator('main:not(.hidden) button, main:not(.hidden) [role="button"]')
              .filter({ hasText: /扫尾|扫除|一键扫|Sweep/i })
              .first();
            if (await sweepTrigger.isVisible().catch(() => false)) {
              await navTap(sweepTrigger, isTouch);
              await page.waitForTimeout(260);
              await crawler.exploreState(1, [seed.label, 'SweepDialog'], async () => {
                await seed.open().catch(() => false);
              });
              await closeAnyQuiet(page);
            }
          }
          // 若是 Thread 入口，额外探测图片灯箱 Lightbox、楼中楼评论 FloorCommentsSheet 及「更多操作」菜单中的离线存档/导出与顶贴弹窗
          if (seed.label === 'Thread' && crawler.canExploreMore) {
            const imgTrigger = page
              .locator('[data-lightbox], .image-grid img, figure img, [data-testid*="image-grid"] button, article[data-pid] img[role="button"], article[data-pid] button:has(img)')
              .first();
            if (await imgTrigger.isVisible().catch(() => false)) {
              await navTap(imgTrigger, isTouch);
              await page.waitForTimeout(260);
              await crawler.exploreState(1, ['Thread', 'Lightbox'], async () => {
                await seed.open().catch(() => false);
              });
              await closeAnyQuiet(page);
            }
            const commentBtn = page
              .locator('[data-testid="post-open-comments"], article[data-pid] button')
              .filter({ hasText: /回复|评论|条回复/ })
              .first();
            if (await commentBtn.isVisible().catch(() => false)) {
              await navTap(commentBtn, isTouch);
              await page.waitForTimeout(260);
              await crawler.exploreState(1, ['Thread', 'FloorCommentsSheet'], async () => {
                await seed.open().catch(() => false);
              });
              await closeAnyQuiet(page);
            }
            for (const menuTarget of [
              { label: 'ThreadExportModal', re: /离线存档|导出/ },
              { label: 'ThreadBumpModal', re: /顶贴|顶帖|定时顶/ },
            ]) {
              if (!crawler.canExploreMore) break;
              const moreBtn = page.getByRole('button', { name: '更多操作', exact: true }).first();
              if (!(await moreBtn.isVisible().catch(() => false))) break;
              await navTap(moreBtn, isTouch);
              const menu = page.locator('[role="menu"]').first();
              if (!(await menu.waitFor({ state: 'visible', timeout: 2_000 }).then(() => true).catch(() => false))) continue;
              const item = menu.getByRole('menuitem', { name: menuTarget.re }).first();
              if (await item.isVisible().catch(() => false)) {
                await navTap(item, isTouch);
                await page.waitForTimeout(280);
                await crawler.exploreState(1, ['Thread', menuTarget.label], async () => {
                  await seed.open().catch(() => false);
                });
                await closeAnyQuiet(page);
              } else {
                await page.keyboard.press('Escape').catch(() => {});
              }
            }
          }
          await closeAnyQuiet(page);
        }

        // ===== Scenario B: Unauthenticated Landing + FirstRunDisclaimerModal + LoginDialog (all tabs) =====
        if (crawler.canExploreMore || true) {
          const browser = page.context().browser();
          const targetUrl = appRootUrl;
          if (browser && targetUrl) {
            const vp = page.viewportSize() ?? { width: 390, height: 844 };
            const unauthCtx = await browser.newContext({
              viewport: vp,
              isMobile: true,
              hasTouch: true,
              colorScheme: 'light',
            });
            try {
              await unauthCtx.route('**/api/accounts', async (route) => {
                if (route.request().method() === 'GET') {
                  await route.fulfill({ status: 200, contentType: 'application/json', body: '[]' });
                } else {
                  await route.continue();
                }
              });
              const unauthPage = await unauthCtx.newPage();
              await unauthPage.addInitScript(RUNTIME_EVENT_TRACER_INIT_SCRIPT);
              const unauthV8 = await startV8JsCoverage(unauthPage);
              await unauthPage.goto(targetUrl, { waitUntil: 'domcontentloaded', timeout: 15_000 }).catch(() => {});
              await unauthPage.waitForTimeout(800);

              const unauthCrawler = new UiStateSpaceCrawler(unauthPage, mobileCollector, ctx.records, {
                ...cfg,
                maxStates: Math.max(cfg.maxStates, crawler.stateCount + 16),
                maxStatesPerSeed: 12,
                maxTimePerSeedMs: 18_000,
              });
              unauthCrawler.beginSeed(async () => {
                await unauthPage.waitForTimeout(100);
                return true;
              });
              await unauthCrawler.exploreState(0, ['ScenarioB:UnauthLanding']);

              // Dismiss FirstRunDisclaimerModal so LoginDialog can be opened from unauthenticated Mine/Messages
              const disclaimerBtn = unauthPage
                .getByTestId('first-run-disclaimer-accept')
                .or(unauthPage.locator('dialog[open], [role="dialog"]').getByRole('button', { name: /已知悉|同意|我知道了|继续|开始使用|确认/ }))
                .first();
              if (await disclaimerBtn.isVisible().catch(() => false)) {
                await navTap(disclaimerBtn, true);
                await unauthPage.waitForTimeout(400);
                await unauthCrawler.exploreState(1, ['ScenarioB:UnauthLanding', 'PostDisclaimer']);
              }

              // Navigate to Mine or Messages where unauthenticated users see the Login trigger
              const unauthBottomNav = unauthPage.locator(SELECTORS.mobileBottomNav);
              if (await unauthBottomNav.isVisible().catch(() => false)) {
                const mineTab = unauthBottomNav.getByTestId('nav-item-mine').or(unauthBottomNav.getByTestId('mobile-nav-mine')).first();
                if (await mineTab.isVisible().catch(() => false)) {
                  await navTap(mineTab, true);
                  await unauthPage.waitForTimeout(350);
                }
              }

              // Open LoginDialog if not already visible
              let loginTrigger = unauthPage.getByRole('button', { name: /登录|添加账号/ }).first();
              if (!(await loginTrigger.isVisible().catch(() => false)) && (await unauthBottomNav.isVisible().catch(() => false))) {
                const msgTab = unauthBottomNav.getByTestId('nav-item-messages').or(unauthBottomNav.getByTestId('mobile-nav-messages')).first();
                if (await msgTab.isVisible().catch(() => false)) {
                  await navTap(msgTab, true);
                  await unauthPage.waitForTimeout(350);
                  loginTrigger = unauthPage.getByRole('button', { name: /登录|添加账号/ }).first();
                }
              }
              if (await loginTrigger.isVisible().catch(() => false)) {
                await navTap(loginTrigger, true);
                await unauthPage.waitForTimeout(400);
                await unauthCrawler.exploreState(1, ['ScenarioB:LoginDialog']);
              }
              const loginDlg = unauthPage.locator('dialog[open], [role="dialog"]').filter({ visible: true }).last();
              if (await loginDlg.isVisible().catch(() => false)) {
                const loginTabs = loginDlg.locator('[role="tab"], [role="radio"]');
                const ltc = await loginTabs.count();
                for (let i = 0; i < Math.min(ltc, 6); i += 1) {
                  const tab = loginTabs.nth(i);
                  if (!(await tab.isVisible().catch(() => false))) continue;
                  await navTap(tab, true);
                  await unauthPage.waitForTimeout(260);
                  await unauthCrawler.exploreState(2, ['ScenarioB:LoginDialog', `tab-${i}`]);
                }
              }

              const unauthSnap = await captureRuntimeEventSnapshot(unauthPage);
              if (unauthSnap) {
                eventSnapshots.push(unauthSnap);
              }
              const unauthRaw = await unauthV8.stopRaw();
              if (unauthRaw.length > 0) {
                rawV8EntryLists.push(unauthRaw);
              }
              console.log(`[scenario-b] unauth pass finished (total states=${crawler.stateCount}, unauthRaw=${unauthRaw.length})`);
            } catch (err) {
              console.log(`[scenario-b] error: ${err instanceof Error ? err.message : String(err)}`);
            } finally {
              await unauthCtx.close().catch(() => {});
            }
          }
        }

        // Deterministic fast (~1s) blind-spot DOM/window event probes
        await runBlindSpotEventProbes(page, mobileCollector);
        const mainEventSnap = await captureRuntimeEventSnapshot(page);
        if (mainEventSnap) {
          eventSnapshots.unshift(mainEventSnap);
        }

        frontierExhausted = allSeedsCompleted && !crawler.hitSeedCap;
        console.log(
          `[crawler] done: ${crawler.stateCount} distinct states, ${mobileCollector.stateEdges.length} edges, maxDepth=${mobileCollector.maxDepthReached}, frontierExhausted=${frontierExhausted}, controls=${ctx.records.length}`,
        );
        await syncNativeDialogCalls(page, health);
      } else {

      // ===== 桌面端：保持原有完整审计流程零回归 =====
      const topbarHeader = page.locator('header').filter({ has: page.locator(SELECTORS.topbarNav) }).first();
      await auditScope(ctx, 'shell / topbar', topbarHeader, {
        restoreRoute: async () => {
          await closeAnyQuiet(page);
          await navigateToPage(page, 'home');
        },
      });
      // 显式展开一次侧栏抽屉并探测其内部实时控件
      if (await page.locator(SELECTORS.sidebarToggle).isVisible().catch(() => false)) {
        const sidebarDrawer = await openSidebarDrawer(page);
        await auditScope(ctx, 'overlay / sidebar-drawer', sidebarDrawer, { maxProbe: 25 });
        await closeSidebarDrawer(page, 'backdrop');
      }

      // ===== 1. 首页 Home（含动态发现的顶部 tab / 推荐流 / 热议 / HotTopic） =====
      const homeMain = await navigateToPage(page, 'home');
      await auditScope(ctx, 'home', homeMain, {
        maxProbe: 36,
        restoreRoute: async () => {
          await navigateToPage(page, 'home');
        },
      });
      if (mobileCollector) {
        await probeScrollAndSwipe(page, homeMain, 'home', mobileCollector, { expectNoBodyLock: true });
        await probeLongPressContextMenu(page, homeMain, 'home', mobileCollector);
        await probeOrientationRotate(page, 'home', mobileCollector);
      }
      // 若首页存在「推荐 / 热点 / 进吧」等动态页签，逐一点击发现
      const homeTabGroup = homeMain.locator('[role="tablist"], [role="radiogroup"]').first();
      if (await homeTabGroup.isVisible().catch(() => false)) {
        await probeDynamicSubTabs(ctx, 'home', homeMain, '[role="tab"], [role="radio"]', 5);
      }
      // 移动端尝试进入热点话题详情页 HotTopic
      if (mobile) {
        await closeAnyQuiet(page);
        await navigateToPage(page, 'home').catch(() => {});
        const hotTab = page.getByTestId('home-tab-hot').first();
        if (await hotTab.isVisible().catch(() => false)) {
          await navTap(hotTab, isTouch);
          await page.waitForTimeout(300);
          const hotMain = page.locator(SELECTORS.activeMain).first();
          await auditScope(ctx, 'home / hot', hotMain, { maxProbe: 20 });
          const topicItem = hotMain.locator('[data-testid*="topic-"], button:has-text("热议"), li button, article button').first();
          if (await topicItem.isVisible().catch(() => false)) {
            await navTap(topicItem, isTouch);
            const topicView = page.locator('[data-testid="hot-topic-view"]').first();
            if (await topicView.waitFor({ state: 'visible', timeout: 3_000 }).then(() => true).catch(() => false)) {
              await auditScope(ctx, 'hot-topic', topicView, { maxProbe: 24 });
              if (mobileCollector) {
                await probeNativeBack(page, 'hot-topic', 'hot-topic-view', mobileCollector, async () =>
                  !(await topicView.isVisible().catch(() => false)),
                );
              }
            }
          }
        }
      }

      // ===== 2. 进吧 Forums Hub + 动态进入 1 个真实贴吧（含全部动态发现的吧务/排序/子页签） =====
      await closeAnyQuiet(page);
      const forumsMain = await navigateToPage(page, 'forums');
      await auditScope(ctx, 'forums-hub', forumsMain, {
        maxProbe: 30,
        restoreRoute: async () => {
          await navigateToPage(page, 'forums');
        },
      });
      // 动态寻找 1 个真实贴吧卡片进入（零硬编码贴吧名，排除「添加贴吧」等动作按钮）
      const firstForumBtn = forumsMain
        .locator('button, a[href]')
        .filter({ hasText: /吧$/, hasNotText: /添加贴吧|搜索贴吧|新建贴吧|关注贴吧/ })
        .or(forumsMain.locator('button[aria-label$="吧"], a[aria-label$="吧"]').filter({ hasNotText: /添加|搜索|新建/ }))
        .first();
      let enteredForum = false;
      if (await firstForumBtn.isVisible().catch(() => false)) {
        await navTap(firstForumBtn, isTouch);
        enteredForum = await page
          .locator('[data-testid="forum-section-bar"], main[aria-label*="吧"]')
          .first()
          .waitFor({ state: 'visible', timeout: 5_000 })
          .then(() => true)
          .catch(() => false);
      }
      if (!enteredForum && !mobile) {
        const drawer = await openSidebarDrawer(page);
        const sideForum = drawer.locator('ul button').first();
        if (await sideForum.isVisible().catch(() => false)) {
          await navTap(sideForum, isTouch);
          await page.waitForTimeout(400);
          enteredForum = true;
        }
        await closeSidebarDrawer(page, 'escape').catch(() => {});
      }
      // 移动端兜底：若前序点击导致离开了进吧列表，重新回到进吧并强制进入首个贴吧
      if (!enteredForum && mobile) {
        await closeAnyQuiet(page);
        const fm = await navigateToPage(page, 'forums').catch(() => null);
        if (fm) {
          const retryBtn = fm
            .locator('button, a[href]')
            .filter({ hasText: /吧/, hasNotText: /添加贴吧|搜索贴吧|新建贴吧|关注贴吧|一键签到|今日已签/ })
            .first();
          if (await retryBtn.isVisible().catch(() => false)) {
            await navTap(retryBtn, isTouch);
            enteredForum = await page
              .locator('[data-testid="forum-section-bar"], main[aria-label*="吧"]')
              .first()
              .waitFor({ state: 'visible', timeout: 5_000 })
              .then(() => true)
              .catch(() => false);
          }
        }
      }

      if (enteredForum) {
        const forumMain = page.locator(SELECTORS.activeMain).first();
        const forumAria = (await forumMain.getAttribute('aria-label').catch(() => '')) || '';
        const restoreForum = async () => {
          await closeAnyQuiet(page);
          const topTab = page
            .locator(SELECTORS.topbarNav)
            .getByRole('button')
            .filter({ hasText: forumAria.replace(/吧$/, '') })
            .first();
          if (forumAria && (await topTab.isVisible().catch(() => false))) {
            await navTap(topTab, isTouch);
            await page.waitForTimeout(200);
          }
        };
        await auditScope(ctx, 'forum / default', forumMain, { maxProbe: 35, restoreRoute: restoreForum });
        if (mobileCollector) {
          await probeScrollAndSwipe(page, forumMain, 'forum / default', mobileCollector, { expectNoBodyLock: true });
          await probeLongPressContextMenu(page, forumMain, 'forum / default', mobileCollector);
        }

        // 动态发现并遍历贴吧内全部子标签（帖子 / 关键词 / 申诉 / 日志 / 巡检 / 更多 等）
        const forumSectionGroup = forumMain.locator('[data-testid="forum-section-bar"], [role="radiogroup"], [role="tablist"]').first();
        if (await forumSectionGroup.isVisible().catch(() => false)) {
          const radios = forumSectionGroup.locator('[role="radio"], [role="tab"], button');
          const rc = await radios.count();
          const tabNames: string[] = [];
          for (let i = 0; i < Math.min(rc, 10); i += 1) {
            if (!(await radios.nth(i).isVisible().catch(() => false))) continue;
            const name = (await radios.nth(i).innerText().catch(() => '')).replace(/\s+/g, ' ').trim();
            if (name && !tabNames.includes(name)) tabNames.push(name);
          }
          for (const name of tabNames) {
            const tab = forumSectionGroup.locator('[role="radio"], [role="tab"], button').filter({ hasText: name }).first();
            if (!(await tab.isVisible().catch(() => false))) continue;
            await navTap(tab, isTouch);
            await page.waitForTimeout(320);
            await auditScope(ctx, `forum / ${name}`, forumMain, { maxProbe: 30, restoreRoute: restoreForum });
            if (mobileCollector && /关键词|申诉|日志|管理|更多/.test(name)) {
              await probeInputsAndIme(page, forumMain, `forum / ${name}`, mobileCollector, { maxInputs: 1, simulateHalfScreenIme: false });
            }
          }
          // 切回首个页签再进帖子详情
          const firstTab = forumSectionGroup.locator('[role="radio"], [role="tab"], button').first();
          if (await firstTab.isVisible().catch(() => false)) {
            await navTap(firstTab, isTouch);
            await page.waitForTimeout(280);
          }
        }

        // ===== 3. 动态进入 1 个真实帖子详情 Thread + FloorCommentsSheet + Lightbox + Modals + Reply Composer =====
        let stillInForum = await forumMain
          .locator('[data-testid="forum-section-bar"], article')
          .first()
          .isVisible()
          .catch(() => false);
        if (!stillInForum) {
          await closeAnyQuiet(page);
          await restoreForum();
          stillInForum = await forumMain
            .locator('[data-testid="forum-section-bar"], article')
            .first()
            .isVisible()
            .catch(() => false);
        }
        const firstThreadBtn = stillInForum
          ? forumMain
              .locator('article h3 [role="button"], article h3 button, article a[href], [data-testid^="thread-"] button')
              .filter({ hasNotText: /查看.*档案|点赞|回复|分享|更多|管理/ })
              .first()
          : page.locator('__never__');
        if (await firstThreadBtn.isVisible().catch(() => false)) {
          await navTap(firstThreadBtn, isTouch);
          await page.waitForTimeout(550);
          const threadMain = page.locator(SELECTORS.activeMain).first();
          await auditScope(ctx, 'thread', threadMain, { maxProbe: 38 });
          if (mobileCollector) {
            await probeScrollAndSwipe(page, threadMain, 'thread', mobileCollector, { expectNoBodyLock: true });
            await probeLongPressContextMenu(page, threadMain, 'thread', mobileCollector);
            await probeOrientationRotate(page, 'thread', mobileCollector);
          }

          // 3a. 尝试打开楼中楼评论抽屉 FloorCommentsSheet
          if (mobile) {
            const commentBtn = threadMain
              .locator('article[data-pid] button')
              .filter({ hasText: /回复|评论|条回复/ })
              .first();
            if (await commentBtn.isVisible().catch(() => false)) {
              await navTap(commentBtn, isTouch);
              await page.waitForTimeout(320);
              const commentsSheet = page.locator('[role="dialog"], dialog[open]').filter({ visible: true }).last();
              if (await commentsSheet.isVisible().catch(() => false)) {
                await auditScope(ctx, 'thread / floor-comments-sheet', commentsSheet, { maxProbe: 18 });
                if (mobileCollector) {
                  await probeInputsAndIme(page, commentsSheet, 'thread / floor-comments-sheet', mobileCollector, { maxInputs: 1 });
                  const closed = await probeNativeBack(
                    page,
                    'thread / floor-comments-sheet',
                    'FloorCommentsSheet',
                    mobileCollector,
                    async () => !(await commentsSheet.isVisible().catch(() => false)),
                  );
                  if (!closed) await closeAnyQuiet(page);
                } else {
                  await closeAnyQuiet(page);
                }
              }
            }

            // 3b. 尝试打开图片灯箱 ImageGrid Lightbox
            const imgBtn = threadMain
              .locator('[data-testid*="image-grid"] button, article[data-pid] button:has(img), article[data-pid] img')
              .first();
            if (await imgBtn.isVisible().catch(() => false)) {
              await navTap(imgBtn, isTouch);
              await page.waitForTimeout(280);
              const lightbox = page.locator('[role="dialog"], dialog[open]').filter({ visible: true }).last();
              if (await lightbox.isVisible().catch(() => false)) {
                await auditScope(ctx, 'thread / image-lightbox', lightbox, { maxProbe: 12 });
                if (mobileCollector) {
                  await probeScrollAndSwipe(page, lightbox, 'thread / image-lightbox', mobileCollector);
                  const closed = await probeNativeBack(
                    page,
                    'thread / image-lightbox',
                    'Lightbox',
                    mobileCollector,
                    async () => !(await lightbox.isVisible().catch(() => false)),
                  );
                  if (!closed) await closeAnyQuiet(page);
                } else {
                  await closeAnyQuiet(page);
                }
              }
            }

            // 3c. 尝试打开底部快捷回复栏 Reply Composer Sheet
            const replyBar = threadMain.locator('[data-testid="thread-quick-reply-bar"]').first();
            if (await replyBar.isVisible().catch(() => false)) {
              const trigger = replyBar.locator('button, input, textarea').first();
              if (await trigger.isVisible().catch(() => false)) {
                await navTap(trigger, isTouch);
                await page.waitForTimeout(250);
                if (mobileCollector) {
                  await probeInputsAndIme(page, page.locator('body'), 'thread / reply-composer', mobileCollector, { maxInputs: 1 });
                }
                await page.keyboard.press('Escape').catch(() => {});
              }
            }

            // 3d. 尝试从帖子顶栏「···」菜单打开离线存档 / 顶帖弹窗（ThreadExportModal / ThreadBumpModal）
            const moreBtn = threadMain.getByRole('button', { name: '更多操作', exact: true }).first();
            if (await moreBtn.isVisible().catch(() => false)) {
              await navTap(moreBtn, isTouch);
              const menu = page.locator('[role="menu"]').first();
              if (await menu.waitFor({ state: 'visible', timeout: 2_500 }).then(() => true).catch(() => false)) {
                await auditScope(ctx, 'thread / more-menu', menu, { maxProbe: 12, skipNavigationItems: true });
                const exportItem = menu.getByRole('menuitem', { name: /离线存档|导出/ }).first();
                if (await exportItem.isVisible().catch(() => false)) {
                  await navTap(exportItem, isTouch);
                  const exportDlg = page.locator('[role="dialog"], dialog[open]').filter({ visible: true }).last();
                  if (await exportDlg.waitFor({ state: 'visible', timeout: 2_500 }).then(() => true).catch(() => false)) {
                    await auditScope(ctx, 'thread / export-modal', exportDlg, { maxProbe: 16 });
                    if (mobileCollector) {
                      const closed = await probeNativeBack(
                        page,
                        'thread / export-modal',
                        'ThreadExportModal',
                        mobileCollector,
                        async () => !(await exportDlg.isVisible().catch(() => false)),
                      );
                      if (!closed) await closeAnyQuiet(page);
                    } else {
                      await closeAnyQuiet(page);
                    }
                  }
                } else {
                  await page.keyboard.press('Escape').catch(() => {});
                }
              }
            }
          }

          // ===== 4. 动态点击真实用户头像打开个人档案抽屉 ProfileDrawer（零硬编码用户名） =====
          const profileTrigger = threadMain
            .locator('button[aria-label*="档案"], button[aria-label*="资料"]')
            .first();
          if (await profileTrigger.isVisible().catch(() => false)) {
            await navTap(profileTrigger, isTouch);
            const profileDrawer = page.locator(SELECTORS.profileDrawer);
            if (await profileDrawer.waitFor({ state: 'visible', timeout: 4_000 }).then(() => true).catch(() => false)) {
              await auditScope(ctx, 'drawer / profile', profileDrawer, { maxProbe: 25 });
              const profileGroup = profileDrawer.locator('[role="radiogroup"], [role="tablist"]').first();
              if (await profileGroup.isVisible().catch(() => false)) {
                const tabs = profileGroup.locator('[role="radio"], [role="tab"]');
                const tc = await tabs.count();
                const tNames: string[] = [];
                for (let i = 0; i < tc; i += 1) {
                  const t = (await tabs.nth(i).innerText().catch(() => '')).replace(/\s+/g, ' ').trim();
                  if (t && !tNames.includes(t)) tNames.push(t);
                }
                for (const tName of tNames) {
                  const tabEl = profileGroup.locator('[role="radio"], [role="tab"]').filter({ hasText: tName }).first();
                  if (!(await tabEl.isVisible().catch(() => false))) continue;
                  await navTap(tabEl, isTouch);
                  await page.waitForTimeout(260);
                  await auditScope(ctx, `drawer / profile / ${tName}`, profileDrawer, { maxProbe: 20 });
                }
              }
              if (mobileCollector) {
                await probeOrientationRotate(page, 'drawer / profile', mobileCollector);
                const closed = await probeNativeBack(
                  page,
                  'drawer / profile',
                  'ProfileDrawer',
                  mobileCollector,
                  async () => !(await profileDrawer.isVisible().catch(() => false)),
                );
                if (!closed) {
                  await closeProfile(page, 'button').catch(() => closeProfile(page, 'escape'));
                }
              } else {
                await closeProfile(page, 'button').catch(() => closeProfile(page, 'escape'));
              }
            }
          }

          // 从帖子详情页验证 native_back 返回贴吧列表
          if (mobileCollector) {
            await probeNativeBack(
              page,
              'thread',
              'thread-detail-view',
              mobileCollector,
              async () => !(await threadMain.locator('article[data-pid]').first().isVisible().catch(() => false)),
            );
          }
        }
      }

      // ===== 5. 搜索页 Search（全平台动态入口） =====
      await closeAnyQuiet(page);
      await navigateToPage(page, 'home');
      const searchEntry = mobile
        ? page.getByTestId('mobile-search-btn').first()
        : page.getByTestId('topbar-full-search-btn').first();
      if (await searchEntry.isVisible().catch(() => false)) {
        await navTap(searchEntry, isTouch);
        const searchMain = page.locator('main[aria-label="搜索"]');
        if (await searchMain.waitFor({ state: 'visible', timeout: 4_000 }).then(() => true).catch(() => false)) {
          await auditScope(ctx, 'search / empty', searchMain, { maxProbe: 25 });
          if (mobileCollector) {
            await probeInputsAndIme(page, searchMain, 'search / empty', mobileCollector, { maxInputs: 1 });
          }
          const searchInput = searchMain.locator('input[type="search"], input[role="searchbox"], input[type="text"]').first();
          if (await searchInput.isVisible().catch(() => false)) {
            await searchInput.fill('老街');
            await searchInput.press('Enter');
            await page.waitForTimeout(500);
            await auditScope(ctx, 'search / results', searchMain, { maxProbe: 25 });
            if (mobileCollector) {
              await probeScrollAndSwipe(page, searchMain, 'search / results', mobileCollector);
            }
            const searchTabs = searchMain.locator('[role="tablist"], [role="radiogroup"]').first();
            if (await searchTabs.isVisible().catch(() => false)) {
              await probeDynamicSubTabs(ctx, 'search', searchMain, '[role="tab"], [role="radio"]', 6);
            }
          }
        }
      }

      // ===== 6. 消息中心 Messages（动态遍历侧栏/列表内全部 msg-cat-* 分类 + DM 会话详情） =====
      await closeAnyQuiet(page);
      const messagesMain = await navigateToPage(page, 'messages');
      await auditScope(ctx, 'messages / overview', messagesMain, { maxProbe: 20 });
      const catButtons = messagesMain.locator('[data-testid^="msg-cat-"]');
      const catIds: string[] = [];
      const catCount = await catButtons.count();
      for (let i = 0; i < catCount; i += 1) {
        const tid = await catButtons.nth(i).getAttribute('data-testid');
        if (tid && !catIds.includes(tid)) catIds.push(tid);
      }
      for (const tid of catIds) {
        const btn = messagesMain.getByTestId(tid).first();
        if (!(await btn.isVisible().catch(() => false))) {
          const backBtn = messagesMain.getByRole('button', { name: /返回/ }).first();
          if (await backBtn.isVisible().catch(() => false)) {
            await navTap(backBtn, isTouch);
            await page.waitForTimeout(180);
          }
        }
        if (!(await btn.isVisible().catch(() => false))) continue;
        const label = ((await btn.innerText().catch(() => tid)) || tid).replace(/\s+/g, ' ').trim().slice(0, 16);
        await navTap(btn, isTouch);
        await page.waitForTimeout(280);
        await auditScope(ctx, `messages / ${label}`, messagesMain, { maxProbe: 18 });
        // 若进入私信列表，进一步点击第一条会话测试 DM 详情 + 输入框 IME + native_back
        if (mobile && (/dm|private|私信/i.test(tid) || /私信/.test(label))) {
          const convBtn = messagesMain.locator('button:not([aria-label*="返回"])').filter({ hasNotText: /返回|全部标记已读/ }).first();
          if (await convBtn.isVisible().catch(() => false)) {
            await navTap(convBtn, isTouch);
            await page.waitForTimeout(300);
            await auditScope(ctx, `messages / dm-detail`, messagesMain, { maxProbe: 18 });
            if (mobileCollector) {
              await probeInputsAndIme(page, messagesMain, 'messages / dm-detail', mobileCollector, { maxInputs: 1 });
              await probeNativeBack(page, 'messages / dm-detail', 'dm-conversation', mobileCollector, async () =>
                Boolean(await messagesMain.getByRole('button', { name: /返回/ }).count().catch(() => 0)),
              );
            }
          }
        }
        if (mobile) {
          const backBtn = messagesMain.getByRole('button', { name: /返回/ }).first();
          if (await backBtn.isVisible().catch(() => false)) {
            await navTap(backBtn, isTouch);
            await page.waitForTimeout(180);
          }
        }
      }

      // ===== 7. 移动端专属入口：我的 Mine + 收藏 Bookmarks + 历史 History + 吧务工作台 ModHub =====
      if (mobile) {
        await closeAnyQuiet(page);
        const mineMain = await navigateToPage(page, 'mine');
        await auditScope(ctx, 'mine', mineMain, {
          maxProbe: 20,
          restoreRoute: async () => {
            await navigateToPage(page, 'mine');
          },
        });

        // 收藏夹 Bookmarks
        await closeAnyQuiet(page);
        await navigateToPage(page, 'mine');
        const bookmarksBtn = page.getByTestId('mine-open-bookmarks').first();
        if (await bookmarksBtn.isVisible().catch(() => false)) {
          await navTap(bookmarksBtn, isTouch);
          await page.waitForTimeout(300);
          await auditScope(ctx, 'bookmarks', page.locator(SELECTORS.activeMain).first(), { maxProbe: 20 });
          if (mobileCollector) {
            await probeNativeBack(page, 'bookmarks', 'bookmarks-view', mobileCollector, async () =>
              await page.locator(SELECTORS.mobileBottomNav).isVisible().catch(() => false),
            );
          }
        }

        // 浏览历史 History
        await closeAnyQuiet(page);
        await navigateToPage(page, 'mine');
        const historyBtn = page.getByTestId('mine-open-history').first();
        if (await historyBtn.isVisible().catch(() => false)) {
          await navTap(historyBtn, isTouch);
          await page.waitForTimeout(300);
          await auditScope(ctx, 'history', page.locator(SELECTORS.activeMain).first(), { maxProbe: 20 });
          if (mobileCollector) {
            await probeNativeBack(page, 'history', 'history-view', mobileCollector, async () =>
              await page.locator(SELECTORS.mobileBottomNav).isVisible().catch(() => false),
            );
          }
        }

        // 吧务工作台 ModHub
        await closeAnyQuiet(page);
        await navigateToPage(page, 'mine');
        const modHubBtn = page.getByTestId('mine-open-modhub');
        if (await modHubBtn.isVisible().catch(() => false)) {
          await navTap(modHubBtn, isTouch);
          const hubMain = page.locator('main[aria-label="吧务工作台"]');
          if (await hubMain.waitFor({ state: 'visible', timeout: 4_000 }).then(() => true).catch(() => false)) {
            await auditScope(ctx, 'modhub', hubMain, {
              maxProbe: 25,
              restoreRoute: async () => {
                await navigateToPage(page, 'mine');
                await navTap(page.getByTestId('mine-open-modhub'), isTouch);
              },
            });
          }
        }
      }

      // ===== 8. 吧务三大页：待审箱 Inbox / 巡检与高级规则 Rules / 批量与循封 Batch =====
      await closeAnyQuiet(page);
      const inboxMain = await navigateToPage(page, 'inbox').catch(() => null);
      if (inboxMain) {
        await auditScope(ctx, 'inbox', inboxMain, { maxProbe: 28 });
        if (mobileCollector) {
          await probeOrientationRotate(page, 'inbox', mobileCollector);
        }
      }

      await closeAnyQuiet(page);
      const rulesMain = await navigateToPage(page, 'rules').catch(() => null);
      if (rulesMain) {
        await auditScope(ctx, 'rules / patrol', rulesMain, { maxProbe: 30 });
        await closeAnyQuiet(page);
        await navigateToPage(page, 'rules').catch(() => null);
        // 动态探测进入高级规则编辑器的按钮（兼容 data-testid="open-rules-advanced" 与文案匹配）
        const advBtn = rulesMain
          .locator('[data-testid="open-rules-advanced"]')
          .or(rulesMain.getByRole('button', { name: /高级编辑|高级规则|规则编辑|词库|策略方案/ }))
          .first();
        if (await advBtn.isVisible().catch(() => false)) {
          await navTap(advBtn, isTouch);
          await page.waitForTimeout(420);
          const activeAdv = page.locator(SELECTORS.activeMain).first();
          await auditScope(ctx, 'rules / advanced', activeAdv, { maxProbe: 30 });
          if (mobileCollector) {
            await probeOrientationRotate(page, 'rules / advanced', mobileCollector);
            await probeInputsAndIme(page, activeAdv, 'rules / advanced', mobileCollector, { maxInputs: 1 });
          }
          const advTabs = activeAdv.locator('[role="tablist"], [role="radiogroup"]').first();
          if (await advTabs.isVisible().catch(() => false)) {
            await probeDynamicSubTabs(ctx, 'rules-advanced', activeAdv, '[role="tab"], [role="radio"]', 8);
          }
        }
      }

      await closeAnyQuiet(page);
      const batchMain = await navigateToPage(page, 'batch').catch(() => null);
      if (batchMain) {
        await auditScope(ctx, 'batch / default', batchMain, { maxProbe: 25 });
        const batchGroup = batchMain.locator('[role="radiogroup"], [role="tablist"]').first();
        if (await batchGroup.isVisible().catch(() => false)) {
          await probeDynamicSubTabs(ctx, 'batch', batchMain, '[role="radio"], [role="tab"]', 4);
        }
      }

      // ===== 9. 设置中心 Settings（动态遍历全部可见分类，移动端逐项下钻并回到清单） =====
      await closeAnyQuiet(page);
      const settingsMain = await navigateToPage(page, 'settings');
      if (mobile) {
        const backToSettingsIndex = async () => {
          const bk = page.getByTestId('settings-mobile-back');
          if (await bk.isVisible().catch(() => false)) {
            await navTap(bk, isTouch);
            await page.waitForTimeout(220);
          } else {
            await closeAnyQuiet(page);
            await navigateToPage(page, 'settings').catch(() => {});
            const bk2 = page.getByTestId('settings-mobile-back');
            if (await bk2.isVisible().catch(() => false)) {
              await navTap(bk2, isTouch);
              await page.waitForTimeout(220);
            }
          }
        };

        await backToSettingsIndex();
        // 先收集全部设置清单项（data-testid 或文案），避免 auditScope 点击进入子页后丢失清单
        const indexEntries = await settingsMain.evaluate((root) => {
          const out: Array<{ testId: string; label: string }> = [];
          const seen = new Set<string>();
          for (const b of Array.from(root.querySelectorAll('button:not([data-testid="settings-mobile-back"])'))) {
            const h = b as HTMLElement;
            const cs = window.getComputedStyle(h);
            if (cs.display === 'none' || cs.visibility === 'hidden') continue;
            const testId = (b.getAttribute('data-testid') || '').trim();
            const label = (h.innerText || '').replace(/\s+/g, ' ').trim().split(' ')[0] || testId;
            const key = testId || label;
            if (!key || seen.has(key)) continue;
            seen.add(key);
            out.push({ testId, label: label.slice(0, 24) });
          }
          return out;
        });

        await auditScope(ctx, 'settings / index', settingsMain, {
          maxProbe: 20,
          restoreRoute: backToSettingsIndex,
        });

        for (let idx = 0; idx < indexEntries.length; idx += 1) {
          const entry = indexEntries[idx];
          await closeAnyQuiet(page);
          await backToSettingsIndex();
          const item = entry.testId
            ? settingsMain.getByTestId(entry.testId).first()
            : settingsMain.getByRole('button', { name: new RegExp(entry.label) }).first();
          if (!(await item.isVisible().catch(() => false))) continue;
          await navTap(item, isTouch);
          await page.waitForTimeout(300);
          const subMain = page.locator(SELECTORS.activeMain).first();
          const subScope = `settings / ${entry.label}`;
          await auditScope(ctx, subScope, subMain, {
            maxProbe: 35,
            restoreRoute: async () => {
              await closeAnyQuiet(page);
              await navigateToPage(page, 'settings').catch(() => {});
              await backToSettingsIndex();
              const reItem = entry.testId
                ? settingsMain.getByTestId(entry.testId).first()
                : settingsMain.getByRole('button', { name: new RegExp(entry.label) }).first();
              if (await reItem.isVisible().catch(() => false)) {
                await navTap(reItem, isTouch);
                await page.waitForTimeout(250);
              }
            },
          });
          if (mobileCollector) {
            await probeInputsAndIme(page, subMain, subScope, mobileCollector, {
              maxInputs: 1,
              simulateHalfScreenIme: idx === 1,
            });
            if (idx === 1) {
              await probeOrientationRotate(page, subScope, mobileCollector);
            }
            if (idx === 0) {
              const bkNow = page.getByTestId('settings-mobile-back');
              if (await bkNow.isVisible().catch(() => false)) {
                await probeNativeBack(page, subScope, 'settings-subpage', mobileCollector, async () =>
                  !(await bkNow.isVisible().catch(() => false)),
                );
              }
            }
          }
          await closeAnyQuiet(page);
        }
      } else {
        const nav = settingsMain.getByRole('navigation', { name: '设置分类' });
        const navBtns = nav.getByRole('button');
        const nc = await navBtns.count();
        const sectionNames: string[] = [];
        for (let i = 0; i < nc; i += 1) {
          const b = navBtns.nth(i);
          if (!(await b.isVisible().catch(() => false))) continue;
          const label = (await b.innerText().catch(() => '')).replace(/\s+/g, ' ').trim();
          if (label && !sectionNames.includes(label)) sectionNames.push(label);
        }
        for (const sName of sectionNames) {
          await closeAnyQuiet(page);
          await navigateToPage(page, 'settings');
          const btn = settingsMain
            .getByRole('navigation', { name: '设置分类' })
            .getByRole('button', { name: new RegExp(`^${sName.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}`) })
            .first();
          if (!(await btn.isVisible().catch(() => false))) continue;
          await activateControl(btn, isTouch);
          await page.waitForTimeout(260);
          await auditScope(ctx, `settings / ${sName}`, settingsMain, {
            maxProbe: 35,
            restoreRoute: async () => {
              await closeAnyQuiet(page);
              await navigateToPage(page, 'settings');
            },
          });
          await closeAnyQuiet(page);
        }
      }

      // ===== 10. 全局 AI 助手抽屉 AssistantDrawer =====
      await closeAnyQuiet(page);
      await navigateToPage(page, 'home');
      const assistantDrawer = await openAssistant(page);
      await auditScope(ctx, 'drawer / assistant', assistantDrawer, { maxProbe: 30 });
      if (mobileCollector) {
        await probeInputsAndIme(page, assistantDrawer, 'drawer / assistant', mobileCollector, { maxInputs: 1 });
        await probeOrientationRotate(page, 'drawer / assistant', mobileCollector);
        const closed = await probeNativeBack(
          page,
          'drawer / assistant',
          'AssistantDrawer',
          mobileCollector,
          async () => !(await assistantDrawer.isVisible().catch(() => false)),
        );
        if (!closed) {
          await closeAssistant(page, 'button').catch(() => closeAssistant(page, 'escape'));
        }
      } else {
        await closeAssistant(page, 'button').catch(() => closeAssistant(page, 'escape'));
      }

      // ===== 11. 万能直达 CommandPalette =====
      const palette = await openPalette(page).catch(() => null);
      if (palette) {
        await auditScope(ctx, 'overlay / command-palette', palette, { maxProbe: 20 });
        await page.locator(SELECTORS.paletteInput).fill('城市');
        await page.waitForTimeout(250);
        await auditScope(ctx, 'overlay / command-palette-query', palette, { maxProbe: 15 });
        await closePalette(page);
      }

      await syncNativeDialogCalls(page, health);
      }
    } finally {
      effects.dispose();
      if (v8Handle) {
        const mainRaw = await v8Handle.stopRaw();
        if (mainRaw.length > 0) {
          rawV8EntryLists.unshift(mainRaw);
        }
        jsCoverage = summarizeV8JsCoverage(rawV8EntryLists);
      }
      const durationMs = Date.now() - start;
      const reportPath = path.join(ARTIFACTS_DIR, `CONTROL_COVERAGE_REPORT-${projectName}.md`);
      const markdown = buildMarkdownReport(projectName, isTouch, page.viewportSize(), ctx.records, durationMs);
      fs.mkdirSync(ARTIFACTS_DIR, { recursive: true });
      fs.writeFileSync(reportPath, markdown, 'utf8');
      if (mobileCollector) {
        if (eventSnapshots.length === 0) {
          const fallbackSnap = await captureRuntimeEventSnapshot(page);
          if (fallbackSnap) eventSnapshots.push(fallbackSnap);
        }
        astInventory = analyzeUiAstInventory(REPO_ROOT);
        const mergedSnapshot = mergeRuntimeEventSnapshots(eventSnapshots);
        runtimeEventCoverage = summarizeRuntimeEventCoverage(astInventory.events, mergedSnapshot);
        writeMobileCoverageReports(
          ARTIFACTS_DIR,
          projectName,
          page.viewportSize(),
          ctx.records,
          mobileCollector,
          jsCoverage,
          durationMs,
          { frontierExhausted, astInventory, runtimeEventCoverage },
        );
        await mobileCollector.dispose();
      }
    }

    const reportPath = path.join(ARTIFACTS_DIR, `CONTROL_COVERAGE_REPORT-${projectName}.md`);

    const total = ctx.records.length;
    const passCount = ctx.records.filter((r) => r.status === 'PASS').length;
    const guardedCount = ctx.records.filter((r) => r.status === 'GUARDED').length;
    const deadList = ctx.records.filter((r) => r.status === 'DEAD');
    const errorList = ctx.records.filter((r) => r.status === 'ERROR');

    if (deadList.length > 0 || errorList.length > 0) {
      console.error(`\n[${projectName}] 实时控件审计发现 ${deadList.length} 个 DEAD、${errorList.length} 个 ERROR 控件：`);
      for (const r of [...errorList, ...deadList]) {
        console.error(`  - ${r.status} ${shortProv(r)} :: ${r.note || r.reaction}`);
      }
      console.error(`报告已写入: ${reportPath}\n`);
    }

    expect(total, `至少应动态发现 30 个以上可见交互控件，实际=${total}`).toBeGreaterThanOrEqual(30);
    expect(
      errorList.length,
      `存在 ${errorList.length} 个异常/被遮挡/卡死控件:\n${errorList.map((r) => `  - ${shortProv(r)} :: ${r.note}`).join('\n')}\n详见 ${reportPath}`,
    ).toBe(0);
    expect(
      deadList.length,
      `存在 ${deadList.length} 个零反应死控件:\n${deadList.map((r) => `  - ${shortProv(r)} :: ${r.note}`).join('\n')}\n详见 ${reportPath}`,
    ).toBe(0);
    expect(
      passCount + guardedCount,
      `有效覆盖控件 (${passCount} PASS + ${guardedCount} GUARDED) 必须等于总数 (${total})`,
    ).toBe(total);
    if (runtimeEventCoverage) {
      expect(
        runtimeEventCoverage.handlerErrors.length,
        `存在 ${runtimeEventCoverage.handlerErrors.length} 个未捕获 DOM 事件监听异常:\n${runtimeEventCoverage.handlerErrors.map((e) => `  - ${e.eventType} @ ${e.target}: ${e.message}`).join('\n')}`,
      ).toBe(0);
    }

    health.assertClean(`controls_audit:${projectName}`);
  });
});

/**
 * 仅用于「跨路由 / 子页签切换」的导航点击：先尝试真实 tap/click，
 * 若被前序操作留下的瞬时 Toast 拦截导致超时，则回退 force 点击以免级联阻断后续全应用覆盖；
 * 所有控件审计（auditScope）仍保持 100% 真实非 force 命中校验并如实上报 ERROR！
 */
async function navTap(target: Locator, isTouch: boolean): Promise<void> {
  try {
    if (isTouch) {
      await target.tap({ timeout: 2_500 });
    } else {
      await target.click({ timeout: 2_500 });
    }
  } catch {
    await target.click({ force: true, timeout: 3_000 }).catch(() => {});
  }
}

async function closeAnyQuiet(page: Page): Promise<void> {
  await closePalette(page).catch(() => {});
  await closeProfile(page, 'escape').catch(() => {});
  await closeAssistant(page, 'escape').catch(() => {});
  for (let i = 0; i < 4; i += 1) {
    const dlg = page.locator('dialog[open], [role="dialog"], [role="alertdialog"]').filter({ visible: true }).last();
    if (!(await dlg.isVisible().catch(() => false))) break;
    await page.keyboard.press('Escape').catch(() => {});
    await page.waitForTimeout(120);
    if (await dlg.isVisible().catch(() => false)) {
      const btn = dlg
        .locator('button[aria-label*="关闭"], button:has-text("放弃并切换"), button:has-text("关闭"), button:has-text("取消"), button:has-text("我知道了")')
        .first();
      if (await btn.isVisible().catch(() => false)) {
        await btn.click({ force: true, timeout: 1_500 }).catch(() => {});
        await page.waitForTimeout(120);
      }
    }
  }
  await page.keyboard.press('Escape').catch(() => {});
  const mobileBack = page
    .locator('header:visible button[aria-label*="返回"], button[data-testid="settings-mobile-back"]:visible')
    .first();
  if (!(await page.locator(SELECTORS.mobileBottomNav).isVisible().catch(() => false))) {
    if (await mobileBack.isVisible().catch(() => false)) {
      await mobileBack.click({ force: true, timeout: 1_500 }).catch(() => {});
      await page.waitForTimeout(140);
    }
  }
}
