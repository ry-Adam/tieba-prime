import type { Debugger, WebContents } from 'electron';
import type {
  TabReadOnlySummary,
  TabScreenshotOptions,
  TabScreenshotResult,
} from '../shared/types';

export interface TabWebContentsLookup {
  getWebContents(tabId: string): WebContents | null;
  isLoginTab?(tabId: string): boolean;
}

const LOGIN_HOSTS = new Set(['passport.baidu.com', 'wappass.baidu.com']);

export function isLoginHostUrl(rawUrl: string): boolean {
  try {
    const host = new URL(rawUrl).hostname.toLowerCase();
    for (const loginHost of LOGIN_HOSTS) {
      if (host === loginHost || host.endsWith(`.${loginHost}`)) {
        return true;
      }
    }
    return false;
  } catch {
    return false;
  }
}

interface CdpDomNode {
  nodeType: number;
  nodeName: string;
  nodeValue?: string;
  children?: CdpDomNode[];
  shadowRoots?: CdpDomNode[];
}

const SKIP_TEXT_TAGS = new Set([
  'SCRIPT',
  'STYLE',
  'NOSCRIPT',
  'SVG',
  'TEMPLATE',
  'IFRAME',
  'OBJECT',
  'EMBED',
]);

const MAX_FULL_PAGE_HEIGHT = 16_000;
const MAX_FULL_PAGE_WIDTH = 2_560;
const DEFAULT_SUMMARY_CHARS = 4_000;
const HARD_SUMMARY_CHARS = 16_000;

function extractPlainTextFromDom(root: CdpDomNode, maxChars: number): {
  text: string;
  truncated: boolean;
} {
  const parts: string[] = [];
  let length = 0;
  let truncated = false;

  const visit = (node: CdpDomNode) => {
    if (truncated) return;
    if (node.nodeType === 1 && SKIP_TEXT_TAGS.has(node.nodeName.toUpperCase())) {
      return;
    }
    if (node.nodeType === 3 && node.nodeValue) {
      const normalized = node.nodeValue.replace(/\s+/g, ' ').trim();
      if (normalized) {
        const remaining = maxChars - length;
        if (normalized.length > remaining) {
          parts.push(normalized.slice(0, remaining));
          length = maxChars;
          truncated = true;
          return;
        }
        parts.push(normalized);
        length += normalized.length + 1;
      }
    }
    if (node.children) {
      for (const child of node.children) {
        visit(child);
        if (truncated) return;
      }
    }
    if (node.shadowRoots) {
      for (const rootChild of node.shadowRoots) {
        visit(rootChild);
        if (truncated) return;
      }
    }
  };

  visit(root);
  return {
    text: parts.join(' ').replace(/\s+/g, ' ').trim(),
    truncated,
  };
}

/**
 * 最小权限按需调试通道：
 * - 默认不挂载 debugger；
 * - 仅在截图取证或只读页面摘要时临时 attach('1.3')，并在 finally 中立即 detach；
 * - 严禁向渲染进程暴露脚本求值能力，严禁读取 Cookie。
 */
export class CdpService {
  private readonly lookup: TabWebContentsLookup;
  private readonly locks = new Map<string, Promise<unknown>>();

  constructor(lookup: TabWebContentsLookup) {
    this.lookup = lookup;
  }

  async captureFullPageScreenshot(
    tabId: string,
    options: TabScreenshotOptions = {},
  ): Promise<TabScreenshotResult> {
    const fullPage = options.fullPage !== false;
    return this.runExclusive(tabId, async () => {
      const wc = this.requireWebContents(tabId);
      const url = wc.getURL();
      const title = wc.getTitle();
      if (this.lookup.isLoginTab?.(tabId) || isLoginHostUrl(url)) {
        throw new Error('出于安全考虑，禁止对登录标签页执行截图');
      }

      if (!fullPage) {
        return this.captureViewportFallback(wc, url, title);
      }

      try {
        return await this.withDebugger(wc, async (dbg) => {
          const metrics = (await dbg.sendCommand('Page.getLayoutMetrics')) as {
            contentSize?: { width?: number; height?: number };
            cssContentSize?: { width?: number; height?: number };
            cssLayoutViewport?: { clientWidth?: number; clientHeight?: number };
          };
          const content = metrics.cssContentSize ?? metrics.contentSize ?? {};
          const viewport = metrics.cssLayoutViewport ?? {};
          const width = Math.max(
            1,
            Math.min(
              Math.ceil(content.width ?? viewport.clientWidth ?? 1280),
              MAX_FULL_PAGE_WIDTH,
            ),
          );
          const height = Math.max(
            1,
            Math.min(
              Math.ceil(content.height ?? viewport.clientHeight ?? 720),
              MAX_FULL_PAGE_HEIGHT,
            ),
          );

          const result = (await dbg.sendCommand('Page.captureScreenshot', {
            format: 'png',
            captureBeyondViewport: true,
            fromSurface: true,
            clip: {
              x: 0,
              y: 0,
              width,
              height,
              scale: 1,
            },
          })) as { data: string };

          return {
            dataUrl: `data:image/png;base64,${result.data}`,
            width,
            height,
            fullPage: true,
            url,
            title,
          };
        });
      } catch {
        // If debugger cannot attach (e.g. DevTools is open), degrade to visible viewport screenshot.
        return this.captureViewportFallback(wc, url, title);
      }
    });
  }

  async getReadOnlyPageSummary(
    tabId: string,
    maxChars = DEFAULT_SUMMARY_CHARS,
  ): Promise<TabReadOnlySummary> {
    const safeMax = Number.isFinite(maxChars) ? maxChars : DEFAULT_SUMMARY_CHARS;
    const safeLimit = Math.max(200, Math.min(Math.round(safeMax), HARD_SUMMARY_CHARS));
    return this.runExclusive(tabId, async () => {
      const wc = this.requireWebContents(tabId);
      const url = wc.getURL();
      const title = wc.getTitle();
      if (this.lookup.isLoginTab?.(tabId) || isLoginHostUrl(url)) {
        throw new Error('出于安全考虑，禁止读取登录标签页内容');
      }

      try {
        return await this.withDebugger(wc, async (dbg) => {
          const doc = (await dbg.sendCommand('DOM.getDocument', {
            depth: -1,
            pierce: false,
          })) as { root: CdpDomNode };

          const { text, truncated } = extractPlainTextFromDom(doc.root, safeLimit);
          return {
            url,
            title,
            textExcerpt: text,
            truncated,
          };
        });
      } catch {
        // If debugger cannot attach (e.g. DevTools is open), degrade gracefully instead of throwing.
        return {
          url,
          title,
          textExcerpt: '',
          truncated: false,
        };
      }
    });
  }

  private async captureViewportFallback(
    wc: WebContents,
    url: string,
    title: string,
  ): Promise<TabScreenshotResult> {
    const image = await wc.capturePage();
    const size = image.getSize();
    return {
      dataUrl: image.toDataURL(),
      width: size.width,
      height: size.height,
      fullPage: false,
      url,
      title,
    };
  }

  private requireWebContents(tabId: string): WebContents {
    const wc = this.lookup.getWebContents(tabId);
    if (!wc || wc.isDestroyed()) {
      throw new Error('目标内嵌网页不存在或已关闭');
    }
    return wc;
  }

  private async withDebugger<T>(
    wc: WebContents,
    fn: (dbg: Debugger) => Promise<T>,
  ): Promise<T> {
    const dbg = wc.debugger;
    const alreadyAttached = dbg.isAttached();
    let weAttached = false;

    if (!alreadyAttached) {
      dbg.attach('1.3');
      weAttached = true;
    }

    try {
      return await fn(dbg);
    } finally {
      if (weAttached && !wc.isDestroyed() && dbg.isAttached()) {
        try {
          dbg.detach();
        } catch {
          // Ignore detach race during tab teardown.
        }
      }
    }
  }

  private runExclusive<T>(tabId: string, task: () => Promise<T>): Promise<T> {
    const previous = this.locks.get(tabId) ?? Promise.resolve();
    const resultPromise = previous.then(task);
    const tail = resultPromise.then(
      () => undefined,
      () => undefined,
    );
    this.locks.set(tabId, tail);
    void tail.then(() => {
      if (this.locks.get(tabId) === tail) {
        this.locks.delete(tabId);
      }
    });
    return resultPromise;
  }
}
