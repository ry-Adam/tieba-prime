import { expect, type Page } from '@playwright/test';

const FORBIDDEN_UI_TERMS = [
  'SillyTavern',
  'TauriTavern',
  'Prompt Manager',
  'Lorebook',
  'World Info',
  'Outlets',
  'Sidecar',
  'WebContentsView',
  'CDP',
  'Partition',
  'Confirm Token',
  'C0/C1/C2',
  'L1/L2',
  'Token 桶',
  '智能识别成分',
  '成分分析',
  'SWR',
];

const DIRTY_TEXT_PATTERNS = [
  /\bundefined\b/,
  /\bNaN\b/,
  /\[object Object\]/,
];

const RAW_ENUM_PATTERN =
  /类型：\s*(thread|post|comment)\b|\b(spam_ad|boundary_review|dry_run_match|block_user|unblock_user|forum_patrol|browse_filter|interest_radar|delete_post)\b/;

export interface HealthTrackerOptions {
  /** 允许特定预期状态码的 API URL 正则（如错误恢复演练） */
  allowApiStatus?: (status: number, url: string) => boolean;
  /** 允许特定预期控制台错误文本（如故意拦截 503 测试） */
  allowConsoleError?: (text: string) => boolean;
}

export interface HealthTracker {
  consoleErrors: string[];
  pageErrors: string[];
  serverErrors: string[];
  failedResponses: string[];
  nativeDialogs: string[];
  assertClean: (contextLabel: string) => void;
}

/**
 * 挂接全维度运行时健康监听器：
 * - 通过 `addInitScript` 提前拦截 `window.alert` / `window.confirm` / `window.prompt`
 * - 同时监听 Playwright `dialog`、`pageerror`、`console.error` 与 HTTP 4xx/5xx 响应
 */
export function attachHealthTracker(
  page: Page,
  options: HealthTrackerOptions = {},
): HealthTracker {
  const tracker: HealthTracker = {
    consoleErrors: [],
    pageErrors: [],
    serverErrors: [],
    failedResponses: [],
    nativeDialogs: [],
    assertClean(contextLabel: string) {
      expect(
        tracker.nativeDialogs,
        `[${contextLabel}] 严禁调用浏览器原生 alert/confirm/prompt 弹窗`,
      ).toEqual([]);
      expect(
        tracker.pageErrors,
        `[${contextLabel}] 存在未捕获页面异常`,
      ).toEqual([]);
      expect(
        tracker.consoleErrors,
        `[${contextLabel}] 存在控制台错误`,
      ).toEqual([]);
      expect(
        tracker.serverErrors,
        `[${contextLabel}] 存在 HTTP 5xx 服务端错误`,
      ).toEqual([]);
      expect(
        tracker.failedResponses,
        `[${contextLabel}] 存在未预期的 4xx/5xx API 失败响应`,
      ).toEqual([]);
    },
  };

  // 预先注入原生弹窗拦截器，确保即使无可见 UI 也会被捕获
  void page.addInitScript(() => {
    const win = window as unknown as {
      __tiebaNativeDialogCalls?: string[];
      alert: (msg?: unknown) => void;
      confirm: (msg?: unknown) => boolean;
      prompt: (msg?: unknown, def?: unknown) => string | null;
    };
    win.__tiebaNativeDialogCalls = win.__tiebaNativeDialogCalls || [];
    const record = (kind: string, msg?: unknown) => {
      win.__tiebaNativeDialogCalls!.push(`${kind}: ${String(msg ?? '')}`);
    };
    window.alert = (msg?: unknown) => {
      record('alert', msg);
    };
    window.confirm = (msg?: unknown) => {
      record('confirm', msg);
      return false;
    };
    window.prompt = (msg?: unknown) => {
      record('prompt', msg);
      return null;
    };
  });

  page.on('dialog', async (dialog) => {
    tracker.nativeDialogs.push(`${dialog.type()}: ${dialog.message()}`);
    await dialog.dismiss().catch(() => {});
  });

  page.on('pageerror', (err) => {
    tracker.pageErrors.push(err.message);
  });

  page.on('console', (msg) => {
    if (msg.type() !== 'error') return;
    const text = msg.text();
    if (options.allowConsoleError?.(text)) return;
    tracker.consoleErrors.push(text);
  });

  page.on('response', (res) => {
    const status = res.status();
    const url = res.url();
    if (status >= 500) {
      if (!options.allowApiStatus?.(status, url)) {
        tracker.serverErrors.push(`${status} ${res.request().method()} ${url}`);
      }
    }
    if (status >= 400 && url.includes('/api/')) {
      if (!options.allowApiStatus?.(status, url)) {
        tracker.failedResponses.push(`${status} ${res.request().method()} ${url}`);
      }
    }
  });

  return tracker;
}

/** 从页面内同步读取被 addInitScript 拦截到的原生弹窗记录 */
export async function syncNativeDialogCalls(page: Page, tracker: HealthTracker): Promise<void> {
  try {
    const calls = await page.evaluate(() => {
      const win = window as unknown as { __tiebaNativeDialogCalls?: string[] };
      const list = win.__tiebaNativeDialogCalls ?? [];
      win.__tiebaNativeDialogCalls = [];
      return list;
    });
    tracker.nativeDialogs.push(...calls);
  } catch {
    // 页面尚未就绪或已关闭时忽略
  }
}

/**
 * 等待当前可见的 `<img>` 与头像完成加载或降级终态，避免截图竞态闪烁。
 */
export async function waitForMediaSettled(page: Page, timeoutMs = 4_000): Promise<void> {
  try {
    await page.waitForFunction(
      () => {
        const imgs = Array.from(document.querySelectorAll('img')).filter((img) => {
          const r = img.getBoundingClientRect();
          return r.width > 0 && r.height > 0;
        });
        const imgsDone = imgs.every((img) => img.complete);
        const loadingAvatars = document.querySelectorAll('[data-avatar-state="loading"]');
        return imgsDone && loadingAvatars.length === 0;
      },
      undefined,
      { timeout: timeoutMs },
    );
  } catch {
    // 外链图片极端超时时由后续 auditDomHealth 记录明细
  }
}

/**
 * 等待首页「各吧新动态」列表完成加载进入终态（出现真实帖子卡片或明确空态，且无转圈/骨架占位）。
 */
export async function waitForHomeDigestSettled(page: Page, timeoutMs = 10_000): Promise<void> {
  await page.waitForFunction(
    () => {
      const feed = document.querySelector('[data-testid="home-recommend-feed"]');
      if (feed) {
        const hasLoading =
          feed.querySelector('[aria-busy="true"], [role="status"], .animate-spin, .animate-pulse') !==
            null || (feed.textContent?.includes('正在加载') ?? false);
        if (hasLoading) return false;
        const cards = feed.querySelectorAll('[data-testid="feed-card"]');
        const hasEmpty = /暂无推荐内容|先关注|登录后查看|已经到底/.test(feed.textContent || '');
        return cards.length > 0 || hasEmpty;
      }
      const headings = Array.from(document.querySelectorAll('section')).filter((sec) =>
        /关注动态|各吧新动态/.test(sec.textContent || ''),
      );
      if (headings.length === 0) return false;
      const sec = headings[0];
      const hasLoading =
        sec.querySelector('[aria-busy="true"], [role="status"], .animate-spin, .animate-pulse') !==
          null || (sec.textContent?.includes('加载中') ?? false);
      if (hasLoading) return false;
      const threadButtons = Array.from(sec.querySelectorAll('ul > li button')).filter(
        (btn) => (btn.textContent || '').trim().length > 0,
      );
      const hasEmpty = sec.textContent?.includes('点进上面的贴吧看看新帖') ?? false;
      return threadButtons.length > 0 || hasEmpty;
    },
    undefined,
    { timeout: timeoutMs },
  );
  await waitForMediaSettled(page);
}

export interface DomAuditOptions {
  /** 是否严格断言外部 http(s) 图片 naturalWidth > 0（默认 true，fixture 无外网时可设 false） */
  strictExternalImages?: boolean;
  /** 是否将移动端触控热区 < 32px 视为硬失败（默认仅记录报告并打印警告） */
  strictTouchTargets?: boolean;
  /** 跳过图片等待（如刚 mock 503 错误态时） */
  skipMediaWait?: boolean;
}

export interface DomAuditResult {
  horizontalOverflowPx: number;
  brokenImages: string[];
  externalImgIssues: string[];
  stuckAvatars: string[];
  missingFallbackMonograms: string[];
  clippedTabs: string[];
  smallTouchTargets: Array<{ name: string; width: number; height: number }>;
  forbiddenTerms: string[];
  dirtyTextSamples: string[];
  rawEnumLeaks: string[];
  tinyInteractiveCount: number;
  occludedButtons: string[];
  nativeDialogCalls: string[];
}

export async function auditDomHealth(
  page: Page,
  label: string,
  options: DomAuditOptions = {},
): Promise<DomAuditResult> {
  if (!options.skipMediaWait) {
    await waitForMediaSettled(page);
  }

  const report = await page.evaluate(
    ({ forbiddenTerms }) => {
      const docEl = document.documentElement;
      const horizontalOverflowPx = Math.max(0, docEl.scrollWidth - docEl.clientWidth);

      // 1. 被 addInitScript 拦截到的原生弹窗调用
      const win = window as unknown as { __tiebaNativeDialogCalls?: string[] };
      const nativeDialogCalls = [...(win.__tiebaNativeDialogCalls ?? [])];

      // 2. 破图与外链图片 referrerpolicy 审查
      const brokenImages: string[] = [];
      const externalImgIssues: string[] = [];
      for (const img of Array.from(document.querySelectorAll('img'))) {
        const rect = img.getBoundingClientRect();
        if (rect.width === 0 || rect.height === 0) continue;
        const rawSrc = img.getAttribute('src') || '';
        const isExternal = /^https?:\/\//i.test(rawSrc);

        // 头像内降级隐藏的图片不按破图误报，由 [data-avatar-state] 独立校验
        const insideAvatar = !!img.closest('[data-avatar-state]');
        if (!insideAvatar && img.complete && img.naturalWidth === 0) {
          brokenImages.push(rawSrc || img.alt || '<img without src>');
        }
        if (isExternal) {
          const policy = (img.getAttribute('referrerpolicy') || img.referrerPolicy || '').toLowerCase();
          if (policy !== 'no-referrer') {
            externalImgIssues.push(`missing no-referrer: ${rawSrc.slice(0, 80)}`);
          } else if (img.complete && img.naturalWidth === 0) {
            externalImgIssues.push(`broken external img: ${rawSrc.slice(0, 80)}`);
          }
        }
      }

      // 3. [data-avatar-state] 终态与首字兜底可见性校验
      const stuckAvatars: string[] = [];
      const missingFallbackMonograms: string[] = [];
      for (const el of Array.from(document.querySelectorAll<HTMLElement>('[data-avatar-state]'))) {
        const rect = el.getBoundingClientRect();
        if (rect.width === 0 || rect.height === 0) continue;
        const state = el.getAttribute('data-avatar-state') || '';
        if (state === 'broken' || state === 'loading') {
          stuckAvatars.push(`state=${state} text=${(el.textContent || '').trim().slice(0, 12)}`);
        }
        if (state === 'empty' || state === 'fallback') {
          const monogram = (el.textContent || '').trim();
          if (!monogram) {
            missingFallbackMonograms.push(`state=${state} without monogram`);
          }
        }
      }

      // 4. 禁止技术黑话与脏文本
      const bodyText = document.body?.innerText || '';
      const foundForbidden = forbiddenTerms.filter((term) => bodyText.includes(term));

      const dirtySamples: string[] = [];
      const rawEnumLeaks: string[] = [];
      const rawEnumRe =
        /类型：\s*(thread|post|comment)\b|\b(spam_ad|boundary_review|dry_run_match|block_user|unblock_user|forum_patrol|browse_filter|interest_radar|delete_post)\b/;
      for (const line of bodyText.split('\n')) {
        const trimmed = line.trim();
        if (!trimmed) continue;
        if (/\bundefined\b|\bNaN\b|\[object Object\]/.test(trimmed) && dirtySamples.length < 5) {
          dirtySamples.push(trimmed.slice(0, 80));
        }
        if (rawEnumRe.test(trimmed) && rawEnumLeaks.length < 5) {
          rawEnumLeaks.push(trimmed.slice(0, 80));
        }
        if (dirtySamples.length >= 5 && rawEnumLeaks.length >= 5) break;
      }

      // 5. Tablist 裁切检测（可见 tab 若被容器硬裁切且容器不可横向滚动则告警）
      const clippedTabs: string[] = [];
      for (const list of Array.from(document.querySelectorAll<HTMLElement>('[role="tablist"]'))) {
        const lr = list.getBoundingClientRect();
        if (lr.width === 0 || lr.height === 0) continue;
        const style = window.getComputedStyle(list);
        const scrollableX =
          (style.overflowX === 'auto' || style.overflowX === 'scroll') &&
          list.scrollWidth > list.clientWidth + 2;
        if (scrollableX) continue;
        for (const tab of Array.from(list.querySelectorAll<HTMLElement>('[role="tab"]'))) {
          const tr = tab.getBoundingClientRect();
          if (tr.width === 0 || tr.height === 0) continue;
          if (tr.right > lr.right + 2 || tr.left < lr.left - 2) {
            clippedTabs.push((tab.innerText || tab.getAttribute('aria-label') || 'tab').trim().slice(0, 24));
          }
        }
      }

      // 6. 可交互控件尺寸、移动端触控热区 (<32px) 与遮挡检测（Round 7 降噪收敛）
      const isNarrow = window.innerWidth < 768;
      let tinyInteractiveCount = 0;
      const smallTouchTargets: Array<{ name: string; width: number; height: number }> = [];
      const occludedButtons: string[] = [];

      // 若存在打开的模态弹窗/命令面板/抽屉覆盖层，则仅审计该最顶层容器内部控件，避免将合法遮罩背景误报为 occluded
      const overlayCandidates = Array.from(
        document.querySelectorAll<HTMLElement>(
          'dialog[open], [role="dialog"][aria-modal="true"], [data-testid="command-palette"], [data-overlay-active="true"]',
        ),
      ).filter((el) => {
        const s = window.getComputedStyle(el);
        if (s.display === 'none' || s.visibility === 'hidden' || s.opacity === '0') return false;
        const rect = el.getBoundingClientRect();
        return rect.width > 0 && rect.height > 0;
      });
      const activeDrawer = Array.from(
        document.querySelectorAll<HTMLElement>(
          'aside[data-sidebar-state="open"], aside[aria-modal="true"]',
        ),
      ).find((el) => {
        const s = window.getComputedStyle(el);
        const rect = el.getBoundingClientRect();
        return s.display !== 'none' && s.visibility !== 'hidden' && rect.width > 0 && rect.height > 0;
      });
      // 若页面存在打开的原生侧栏/档案抽屉且覆盖视口，也纳入顶层交互层判断
      const drawerOverlays = Array.from(
        document.querySelectorAll<HTMLElement>('aside'),
      ).filter((el) => {
        const s = window.getComputedStyle(el);
        if (s.display === 'none' || s.visibility === 'hidden' || s.opacity === '0') return false;
        if (s.position !== 'fixed' && s.position !== 'absolute') return false;
        const rect = el.getBoundingClientRect();
        const heading = el.querySelector('h2')?.textContent?.trim();
        return (
          rect.width > 120 &&
          rect.height > 200 &&
          (heading === '个人档案' || heading === '助手' || el.getAttribute('data-sidebar-state') === 'open')
        );
      });
      const topOverlay =
        overlayCandidates[overlayCandidates.length - 1] ??
        activeDrawer ??
        drawerOverlays[drawerOverlays.length - 1] ??
        null;

      const isStickyChromeAncestor = (el: Element | null): boolean => {
        let cur: Element | null = el;
        while (cur && cur !== document.body && cur !== document.documentElement) {
          const tag = cur.tagName.toLowerCase();
          if (
            tag === 'header' ||
            tag === 'nav' ||
            cur.getAttribute('data-sticky-chrome') === 'true' ||
            cur.getAttribute('data-testid') === 'mobile-bottom-nav' ||
            cur.getAttribute('data-testid') === 'thread-quick-reply-bar' ||
            cur.getAttribute('data-testid') === 'topbar-nav'
          ) {
            return true;
          }
          const cs = window.getComputedStyle(cur);
          if (cs.position === 'fixed' || cs.position === 'sticky') {
            return true;
          }
          cur = cur.parentElement;
        }
        return false;
      };

      const isInScrollableContainer = (el: Element): boolean => {
        let cur: Element | null = el.parentElement;
        while (cur && cur !== document.body && cur !== document.documentElement) {
          const cs = window.getComputedStyle(cur);
          if (
            (cs.overflowY === 'auto' || cs.overflowY === 'scroll') &&
            cur.scrollHeight > cur.clientHeight + 2
          ) {
            return true;
          }
          cur = cur.parentElement;
        }
        return false;
      };

      const isInlineTextLinkButton = (btn: HTMLElement): boolean => {
        if (btn.hasAttribute('data-inline-link') || btn.getAttribute('data-inline-link') === 'true') {
          return true;
        }
        const cs = window.getComputedStyle(btn);
        // 真正行内文本链接（无背景/边框且 display 为 inline，或位于标题/作者信息流文本链接里）
        if (cs.display === 'inline') return true;
        if (btn.closest('h1, h2, h3, h4, p')) {
          const hasChrome =
            btn.classList.contains('btn') ||
            btn.classList.contains('chip') ||
            btn.getAttribute('role') === 'tab';
          if (!hasChrome) return true;
        }
        // 纯文字跳转按钮（无 btn/chip/tab 样式、透明背景、无边框、高度偏文本行高 <= 26px）
        const isUnstyled =
          !btn.classList.contains('btn') &&
          !btn.classList.contains('chip') &&
          btn.getAttribute('role') !== 'tab' &&
          btn.querySelector('svg') === null &&
          (cs.backgroundColor === 'rgba(0, 0, 0, 0)' || cs.backgroundColor === 'transparent') &&
          (cs.borderTopWidth === '0px' || cs.borderTopStyle === 'none');
        if (isUnstyled) {
          const rect = btn.getBoundingClientRect();
          // 信息流帖子标题/作者名/文字跳转等纯文字行内按钮（不含独立控件）
          if (rect.height <= 26 && (btn.closest('article, li, [data-testid="message-item"]') || btn.innerText.includes('→'))) {
            return true;
          }
        }
        return false;
      };

      const scanRoot = topOverlay ?? document;
      const buttons = Array.from(
        scanRoot.querySelectorAll<HTMLElement>('button:not([disabled]), [role="tab"]'),
      );
      for (const btn of buttons.slice(0, 100)) {
        const style = window.getComputedStyle(btn);
        if (style.display === 'none' || style.visibility === 'hidden' || style.opacity === '0') {
          continue;
        }
        const r = btn.getBoundingClientRect();
        if (r.width === 0 || r.height === 0) continue;
        if (r.width < 16 || r.height < 16) {
          tinyInteractiveCount += 1;
        }
        const name = (btn.innerText || btn.getAttribute('aria-label') || btn.tagName)
          .replace(/\s+/g, ' ')
          .trim()
          .slice(0, 32);
        if (
          isNarrow &&
          r.height < 32 &&
          r.top >= 0 &&
          r.bottom <= window.innerHeight &&
          !isInlineTextLinkButton(btn)
        ) {
          smallTouchTargets.push({
            name: name || '<unnamed>',
            width: Math.round(r.width),
            height: Math.round(r.height),
          });
        }
        if (
          r.top >= 0 &&
          r.left >= 0 &&
          r.bottom <= window.innerHeight &&
          r.right <= window.innerWidth
        ) {
          const cx = r.left + r.width / 2;
          const cy = r.top + r.height / 2;
          const topEl = document.elementFromPoint(cx, cy);
          if (topEl && topEl !== btn && !btn.contains(topEl) && !topEl.contains(btn)) {
            // 排除滚动容器内被粘性/固定顶底壳层自然截住的边缘按钮
            if (isStickyChromeAncestor(topEl) && isInScrollableContainer(btn)) {
              continue;
            }
            // 排除无顶层遮罩记录时，固定在抽屉/面板后方的非顶层按钮仅当命中已知合法背景遮罩元素时忽略
            const topStyle = window.getComputedStyle(topEl);
            if (
              topEl.getAttribute('aria-hidden') === 'true' &&
              topStyle.position === 'fixed' &&
              topOverlay !== null
            ) {
              continue;
            }
            occludedButtons.push(name);
          }
        }
      }

      return {
        horizontalOverflowPx,
        brokenImages,
        externalImgIssues,
        stuckAvatars,
        missingFallbackMonograms,
        clippedTabs,
        smallTouchTargets: smallTouchTargets.slice(0, 20),
        forbiddenTerms: foundForbidden,
        dirtyTextSamples: dirtySamples,
        rawEnumLeaks,
        tinyInteractiveCount,
        occludedButtons: occludedButtons.slice(0, 10),
        nativeDialogCalls,
      };
    },
    { forbiddenTerms: FORBIDDEN_UI_TERMS },
  );

  expect(
    report.nativeDialogCalls,
    `[${label}] 严禁调用 window.alert / confirm / prompt`,
  ).toEqual([]);
  expect(
    report.forbiddenTerms,
    `[${label}] 运行时界面出现禁止的技术黑话或参考代号`,
  ).toEqual([]);
  expect(
    report.dirtyTextSamples,
    `[${label}] 运行时界面出现 undefined / NaN / [object Object] 脏文本`,
  ).toEqual([]);
  expect(
    report.rawEnumLeaks,
    `[${label}] 运行时界面严禁泄漏原始后端枚举或英文实体字面量`,
  ).toEqual([]);
  expect(
    report.horizontalOverflowPx,
    `[${label}] 存在横向滚动溢流（${report.horizontalOverflowPx}px）`,
  ).toBeLessThanOrEqual(2);
  expect(
    report.stuckAvatars,
    `[${label}] 存在停留在 broken/loading 状态的头像`,
  ).toEqual([]);
  expect(
    report.missingFallbackMonograms,
    `[${label}] 存在缺失首字兜底的降级/空头像`,
  ).toEqual([]);
  expect(
    report.brokenImages,
    `[${label}] 存在加载失败的破损图片`,
  ).toEqual([]);
  expect(
    report.clippedTabs,
    `[${label}] 存在被静默裁切的标签页按钮`,
  ).toEqual([]);

  const missingReferrer = report.externalImgIssues.filter((i) => i.startsWith('missing no-referrer'));
  expect(
    missingReferrer,
    `[${label}] 所有外链 http(s) 图片必须显式声明 referrerpolicy="no-referrer"`,
  ).toEqual([]);

  if (options.strictExternalImages !== false) {
    const brokenExternal = report.externalImgIssues.filter((i) => i.startsWith('broken external img'));
    expect(
      brokenExternal,
      `[${label}] 存在加载失败的外链图片`,
    ).toEqual([]);
  }

  if (report.smallTouchTargets.length > 0) {
    if (options.strictTouchTargets) {
      expect(
        report.smallTouchTargets,
        `[${label}] 移动端存在高度小于 32px 的可点击控件`,
      ).toEqual([]);
    } else {
      console.warn(
        `[dom-health:touch-target] ${label}: ${report.smallTouchTargets.length} controls < 32px -> ${report.smallTouchTargets
          .slice(0, 5)
          .map((t) => `${t.name}(${t.width}x${t.height})`)
          .join(', ')}`,
      );
    }
  }

  return report;
}

export async function expectDrawerExitWorks(
  page: Page,
  drawerSelector: string,
  label: string,
): Promise<void> {
  const drawer = page.locator(drawerSelector).first();
  await expect(drawer, `[${label}] 抽屉应当可见`).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(drawer, `[${label}] 按 Esc 键必须能关闭抽屉，不能陷入死胡同`).toBeHidden();
}

export { DIRTY_TEXT_PATTERNS, FORBIDDEN_UI_TERMS, RAW_ENUM_PATTERN };
