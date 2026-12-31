import { type CDPSession, type Locator, type Page } from '@playwright/test';
import fs from 'node:fs';
import path from 'node:path';
import {
  RUNTIME_EVENT_TRACER_INIT_SCRIPT,
  renderAstAndEventCoverageMarkdown,
  type RuntimeEventCoverageSummary,
  type RuntimeEventError,
  type RuntimeEventSnapshot,
  type UiAstInventory,
} from './ui-ast-inventory';

export { RUNTIME_EVENT_TRACER_INIT_SCRIPT };

export type MobileEventType =
  | 'tap'
  | 'input_and_ime'
  | 'value_change'
  | 'scroll_and_swipe'
  | 'overlay_lifecycle'
  | 'native_back'
  | 'orientation_rotate'
  | 'long_press_contextmenu';

export const ALL_MOBILE_EVENT_TYPES: readonly MobileEventType[] = [
  'tap',
  'input_and_ime',
  'value_change',
  'scroll_and_swipe',
  'overlay_lifecycle',
  'native_back',
  'orientation_rotate',
  'long_press_contextmenu',
];

export type MobileEventStatus = 'PASS' | 'FAIL' | 'SKIP';

export interface MobileEventRecord {
  eventType: MobileEventType;
  scope: string;
  target: string;
  status: MobileEventStatus;
  detail: string;
  durationMs: number;
}

export interface ScopeLayoutHealth {
  scope: string;
  viewportWidth: number;
  viewportHeight: number;
  scrollWidth: number;
  overflowPx: number;
  totalControls: number;
  smallTargetsUnder36: number;
  smallTargetsUnder32: number;
  mediumTargets32To43: number;
  comfortableTargets44Plus: number;
  smallestTargetSamples: string[];
}

export interface JsChunkCoverageEntry {
  chunk: string;
  url: string;
  category: 'app' | 'vendor';
  loaded: boolean;
  usedBytes: number;
  totalBytes: number;
  coveragePct: number;
  executedFunctions: number;
  totalFunctions: number;
  functionCoveragePct: number;
}

export const SCREEN_CHUNK_RE =
  /(View|Modal|Dialog|Sheet|Drawer|Lightbox|Palette|Pane|Panel|Section|Content|Keywords|Appeals|Logs|Admin|ImageGrid)-.+\.js$/i;

export interface ScreenChunkLedgerEntry {
  chunk: string;
  loaded: boolean;
  coveragePct: number;
  functionCoveragePct: number;
  executedFunctions: number;
  totalFunctions: number;
  totalBytes: number;
}

export interface JsCoverageSummary {
  appChunksLoaded: number;
  appChunksTotalOnDisk: number;
  appUsedBytes: number;
  appTotalBytes: number;
  appCoveragePct: number;
  appExecutedFunctions: number;
  appTotalFunctions: number;
  appFunctionCoveragePct: number;
  vendorUsedBytes: number;
  vendorTotalBytes: number;
  vendorCoveragePct: number;
  vendorExecutedFunctions: number;
  vendorTotalFunctions: number;
  vendorFunctionCoveragePct: number;
  overallUsedBytes: number;
  overallTotalBytes: number;
  overallCoveragePct: number;
  overallExecutedFunctions: number;
  overallTotalFunctions: number;
  overallFunctionCoveragePct: number;
  screenChunkHitRate: { reached: number; total: number; pct: number };
  unreachedScreenChunks: ScreenChunkLedgerEntry[];
  coldScreenChunks: ScreenChunkLedgerEntry[];
  chunks: JsChunkCoverageEntry[];
}

export interface MobileCoverageControlRecord {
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
  status: 'PASS' | 'GUARDED' | 'DEAD' | 'ERROR';
  reaction: string;
  note: string;
}

export interface UiStateSignature {
  hash: string;
  route: string;
  mainLabel: string;
  overlayStack: string[];
  activeSelections: string[];
  headings: string[];
  controlSigCount: number;
  displayName: string;
}

export interface UiStateNode {
  hash: string;
  displayName: string;
  depth: number;
  breadcrumb: string[];
  route: string;
  mainLabel: string;
  overlayStack: string[];
  activeSelections: string[];
  headings: string[];
  controlsDiscovered: number;
  controlsAudited: number;
  pass: number;
  guarded: number;
  dead: number;
  error: number;
  overflowPx: number;
  smallTargetsUnder36: number;
}

export interface UiStateEdge {
  fromHash: string;
  toHash: string;
  viaLabel: string;
  viaTestId: string;
  depth: number;
}

export class MobileEventCollector {
  readonly events: MobileEventRecord[] = [];
  readonly layoutHealth: ScopeLayoutHealth[] = [];
  readonly stateNodes = new Map<string, UiStateNode>();
  readonly stateEdges: UiStateEdge[] = [];
  maxDepthReached = 0;

  private readonly seenLayoutScopes = new Set<string>();
  private readonly seenEventKeys = new Set<string>();
  private readonly seenEdgeKeys = new Set<string>();
  private cdp: CDPSession | null = null;
  private cdpAttempted = false;

  record(
    eventType: MobileEventType,
    scope: string,
    target: string,
    status: MobileEventStatus,
    detail: string,
    durationMs = 0,
  ): void {
    this.events.push({
      eventType,
      scope,
      target: target.slice(0, 80),
      status,
      detail: detail.slice(0, 240),
      durationMs: Math.max(0, Math.round(durationMs)),
    });
  }

  hasScopeEvent(eventType: MobileEventType, scope: string): boolean {
    return this.seenEventKeys.has(`${eventType}|${scope}`);
  }

  markScopeEvent(eventType: MobileEventType, scope: string): void {
    this.seenEventKeys.add(`${eventType}|${scope}`);
  }

  recordLayoutHealth(entry: ScopeLayoutHealth): void {
    if (this.seenLayoutScopes.has(entry.scope)) return;
    this.seenLayoutScopes.add(entry.scope);
    this.layoutHealth.push(entry);
  }

  registerStateNode(node: UiStateNode): void {
    if (!this.stateNodes.has(node.hash)) {
      this.stateNodes.set(node.hash, node);
      if (node.depth > this.maxDepthReached) this.maxDepthReached = node.depth;
    }
  }

  recordStateEdge(edge: UiStateEdge): void {
    const k = `${edge.fromHash}->${edge.toHash}|${edge.viaTestId || edge.viaLabel}`;
    if (this.seenEdgeKeys.has(k)) return;
    this.seenEdgeKeys.add(k);
    this.stateEdges.push(edge);
  }

  async getCdp(page: Page): Promise<CDPSession | null> {
    if (this.cdp) return this.cdp;
    if (this.cdpAttempted) return null;
    this.cdpAttempted = true;
    try {
      this.cdp = await page.context().newCDPSession(page);
      return this.cdp;
    } catch {
      return null;
    }
  }

  async dispose(): Promise<void> {
    if (this.cdp) {
      await this.cdp.detach().catch(() => {});
      this.cdp = null;
    }
  }

  summarizeByEventType(): Array<{
    eventType: MobileEventType;
    tested: number;
    pass: number;
    fail: number;
    skip: number;
    passRatePct: number;
    sampleTargets: string[];
  }> {
    return ALL_MOBILE_EVENT_TYPES.map((eventType) => {
      const list = this.events.filter((e) => e.eventType === eventType);
      const pass = list.filter((e) => e.status === 'PASS').length;
      const fail = list.filter((e) => e.status === 'FAIL').length;
      const skip = list.filter((e) => e.status === 'SKIP').length;
      const tested = pass + fail;
      const passRatePct = tested > 0 ? Number(((pass / tested) * 100).toFixed(2)) : 0;
      const sampleTargets = Array.from(new Set(list.map((e) => `${e.scope}: ${e.target}`))).slice(0, 3);
      return { eventType, tested, pass, fail, skip, passRatePct, sampleTargets };
    });
  }
}

function fnv1aHex(input: string): string {
  let h = 0x811c9dc5;
  for (let i = 0; i < input.length; i += 1) {
    h ^= input.charCodeAt(i);
    h = Math.imul(h, 0x01000193);
  }
  return (h >>> 0).toString(16).padStart(8, '0');
}

/**
 * Compute a deterministic structural UI state fingerprint for the currently visible screen.
 * Distinguishes non-overlapping sub-pages, tabs, accordions, drawers, sheets, modals, and pickers,
 * while collapsing identical dynamic list instances (e.g. thread #123 vs thread #456).
 */
export async function computeUiStateFingerprint(page: Page): Promise<UiStateSignature> {
  const raw = await page.evaluate(() => {
    const normText = (s: string | null | undefined, max = 36) =>
      (s || '')
        .replace(/\d{4}-\d{2}-\d{2}[^ ]*/g, ':date')
        .replace(/\d{1,2}:\d{2}(:\d{2})?/g, ':time')
        .replace(/\b\d+\b/g, '#')
        .replace(/\s+/g, ' ')
        .trim()
        .slice(0, max);

    const normPath = (loc: Location) => {
      const p = (loc.pathname + (loc.hash || ''))
        .replace(/\/\d+/g, '/:id')
        .replace(/\/[a-f0-9]{12,}/gi, '/:hash');
      return p || '/';
    };

    const isVis = (el: Element): boolean => {
      const h = el as HTMLElement;
      if (h.hidden || el.closest('.hidden, [hidden]')) return false;
      const cs = window.getComputedStyle(h);
      if (cs.display === 'none' || cs.visibility === 'hidden' || Number(cs.opacity) === 0) return false;
      const r = h.getBoundingClientRect();
      return r.width >= 20 && r.height >= 20;
    };

    const mainEl =
      Array.from(document.querySelectorAll('main')).find((m) => !m.classList.contains('hidden') && isVis(m)) ??
      document.body;
    const rawMainLabel = mainEl.getAttribute('aria-label') || '';
    const mainLabel = normText(rawMainLabel, 28) || 'app';

    const overlayCandidates = Array.from(
      document.querySelectorAll(
        'dialog[open], [role="dialog"], [role="alertdialog"], [role="menu"], [role="listbox"], aside[aria-label], aside.vv-drawer, aside.fixed',
      ),
    ).filter((el) => isVis(el));

    const overlayStack = overlayCandidates.map((el) => {
      const tag = el.tagName.toLowerCase();
      const role = el.getAttribute('role') || tag;
      const heading = el.querySelector('h1, h2, h3')?.textContent;
      const label = normText(
        el.getAttribute('aria-label') || el.getAttribute('data-testid') || heading || '',
        28,
      );
      return `${tag}:${role}:${label || 'panel'}`;
    });

    const activeSurface: Element = overlayCandidates.length > 0 ? overlayCandidates[overlayCandidates.length - 1] : mainEl;

    const activeSelections: string[] = [];
    for (const sel of Array.from(
      activeSurface.querySelectorAll(
        '[aria-selected="true"], [aria-checked="true"], [aria-pressed="true"], [aria-expanded="true"], details[open] > summary',
      ),
    )) {
      if (!isVis(sel)) continue;
      const role = sel.getAttribute('role') || sel.tagName.toLowerCase();
      const tid = sel.getAttribute('data-testid') || '';
      const txt = normText(sel.getAttribute('aria-label') || (sel as HTMLElement).innerText, 24);
      const token = `${role}:${tid || txt}`;
      if (token && !activeSelections.includes(token)) activeSelections.push(token);
      if (activeSelections.length >= 16) break;
    }
    activeSelections.sort();

    const headings: string[] = [];
    for (const h of Array.from(activeSurface.querySelectorAll('h1, h2, h3, legend'))) {
      if (!isVis(h)) continue;
      const t = normText((h as HTMLElement).innerText, 28);
      if (t && !headings.includes(t)) headings.push(t);
      if (headings.length >= 10) break;
    }

    // Structural control signature inside the active surface (deduped patterns, not dynamic post titles)
    const ctrlSet = new Set<string>();
    for (const c of Array.from(
      activeSurface.querySelectorAll('button, a[href], [role="tab"], [role="radio"], [role="switch"], select, input[type="search"], input[type="text"], textarea'),
    )) {
      if (!isVis(c)) continue;
      const role = c.getAttribute('role') || c.tagName.toLowerCase();
      const tid = (c.getAttribute('data-testid') || '').replace(/\d+/g, '#');
      const aria = normText(c.getAttribute('aria-label'), 20);
      const ph = normText(c.getAttribute('placeholder'), 16);
      const key = tid ? `${role}#${tid}` : aria ? `${role}@${aria}` : ph ? `${role}?${ph}` : `${role}`;
      ctrlSet.add(key);
      if (ctrlSet.size >= 40) break;
    }
    const controlSigs = Array.from(ctrlSet).sort();

    // Detect whether a thread detail view vs forum list view is shown inside main
    const hasThreadFloors = Boolean(activeSurface.querySelector('article[data-pid]'));
    const hasForumBar = Boolean(activeSurface.querySelector('[data-testid="forum-section-bar"]'));
    const viewKind = hasThreadFloors ? 'thread' : hasForumBar ? 'forum' : '';

    return {
      route: normPath(window.location),
      mainLabel,
      viewKind,
      overlayStack,
      activeSelections,
      headings,
      controlSigs,
    };
  });

  const payload = JSON.stringify(raw);
  const hash = fnv1aHex(payload);
  const topOverlay = raw.overlayStack.length > 0 ? ` [${raw.overlayStack.map((s) => s.split(':').slice(2).join(':') || s).join(' > ')}]` : '';
  const selHint = raw.activeSelections.length > 0 ? ` (${raw.activeSelections.slice(0, 2).map((s) => s.split(':').slice(1).join(':')).join(', ')})` : '';
  const baseName = raw.viewKind ? `${raw.viewKind}:${raw.mainLabel}` : raw.mainLabel;
  const displayName = `${baseName}${topOverlay}${selHint}`.slice(0, 72);

  return {
    hash,
    route: raw.route,
    mainLabel: raw.mainLabel,
    overlayStack: raw.overlayStack,
    activeSelections: raw.activeSelections,
    headings: raw.headings,
    controlSigCount: raw.controlSigs.length,
    displayName,
  };
}

export type RawV8CoverageEntries = Awaited<ReturnType<Page['coverage']['stopJSCoverage']>>;

export interface V8CoverageHandle {
  stop: () => Promise<JsCoverageSummary | null>;
  stopRaw: () => Promise<RawV8CoverageEntries>;
}

/**
 * True V8 innermost-range flattening (O(N log N)).
 *
 * In Chromium V8 `Profiler.ScriptCoverage`, the outer script/module range `[0, len]`
 * has `count: 1` whenever the file loads, while unexecuted functions/branches inside
 * it are emitted as nested sub-ranges with `count: 0`. Filtering `count > 0` alone
 * falsely marks unexecuted holes as covered.
 *
 * Sorting by `startOffset ASC, (endOffset - startOffset) DESC` places the widest
 * parent first and the narrowest child last; maintaining a stack of active ranges
 * guarantees the top of stack is always the narrowest enclosing range for each
 * elementary interval.
 */
export function mergeByteRanges(ranges: Array<{ startOffset: number; endOffset: number; count: number }>): number {
  const dedup = new Map<string, { startOffset: number; endOffset: number; count: number }>();
  for (const r of ranges) {
    if (r.endOffset <= r.startOffset) continue;
    const key = `${r.startOffset}:${r.endOffset}`;
    const prev = dedup.get(key);
    if (!prev || r.count > prev.count) {
      dedup.set(key, { startOffset: r.startOffset, endOffset: r.endOffset, count: r.count });
    }
  }
  const sorted = Array.from(dedup.values()).sort(
    (a, b) => a.startOffset - b.startOffset || (b.endOffset - b.startOffset) - (a.endOffset - a.startOffset),
  );
  if (sorted.length === 0) return 0;

  let covered = 0;
  let prevOffset = 0;
  const stack: Array<{ startOffset: number; endOffset: number; count: number }> = [];

  for (const r of sorted) {
    // Close active ranges that end at or before this range starts
    while (stack.length > 0 && stack[stack.length - 1].endOffset <= r.startOffset) {
      const top = stack.pop()!;
      if (top.endOffset > prevOffset) {
        if (top.count > 0) covered += top.endOffset - prevOffset;
        prevOffset = top.endOffset;
      }
    }
    // Account for the segment leading up to r.startOffset under the current innermost range
    if (stack.length > 0 && r.startOffset > prevOffset) {
      const top = stack[stack.length - 1];
      if (top.count > 0) covered += r.startOffset - prevOffset;
      prevOffset = r.startOffset;
    } else if (r.startOffset > prevOffset) {
      prevOffset = r.startOffset;
    }
    stack.push(r);
  }

  // Flush remaining active ranges on the stack
  while (stack.length > 0) {
    const top = stack.pop()!;
    if (top.endOffset > prevOffset) {
      if (top.count > 0) covered += top.endOffset - prevOffset;
      prevOffset = top.endOffset;
    }
  }

  return covered;
}

function findMatchingAssetsDir(loadedChunkNames: Set<string>): string | null {
  const candidates = [
    process.env.TIEBA_PRIME_WEB_DIR ? path.join(process.env.TIEBA_PRIME_WEB_DIR, 'assets') : '',
    path.resolve(process.cwd(), 'apps/web/dist/assets'),
    path.resolve(process.cwd(), '../../apps/web/dist/assets'),
  ].filter(Boolean);
  // Prefer the assets directory that actually contains the loaded chunk hashes (avoids stale duplicate hashes!)
  let best: string | null = null;
  let bestHits = -1;
  for (const dir of candidates) {
    if (!fs.existsSync(dir)) continue;
    try {
      const files = new Set(fs.readdirSync(dir));
      let hits = 0;
      for (const name of loadedChunkNames) {
        if (files.has(name)) hits += 1;
      }
      if (hits > bestHits) {
        bestHits = hits;
        best = dir;
      }
    } catch {
      // ignore unreadable candidate
    }
  }
  return best;
}

export function summarizeV8JsCoverage(entryLists: RawV8CoverageEntries[]): JsCoverageSummary | null {
  const flatEntries = entryLists.flat();
  if (flatEntries.length === 0) return null;

  const byChunk = new Map<
    string,
    {
      url: string;
      totalBytes: number;
      ranges: Array<{ startOffset: number; endOffset: number; count: number }>;
      // Track per-function max execution count keyed by outer range so merged sessions don't double-count functions
      fnMap: Map<string, boolean>;
    }
  >();

  for (const entry of flatEntries) {
    const url = entry.url || '';
    if (!url.includes('/assets/') || !url.endsWith('.js')) continue;
    let chunkName = url;
    try {
      chunkName = path.basename(new URL(url).pathname);
    } catch {
      chunkName = path.basename(url);
    }
    const totalBytes = entry.source
      ? Buffer.byteLength(entry.source, 'utf8')
      : entry.functions.reduce((m, f) => {
          for (const r of f.ranges) if (r.endOffset > m) m = r.endOffset;
          return m;
        }, 0);
    const existing = byChunk.get(chunkName) ?? {
      url,
      totalBytes: 0,
      ranges: [],
      fnMap: new Map<string, boolean>(),
    };
    existing.totalBytes = Math.max(existing.totalBytes, totalBytes);
    for (const fn of entry.functions) {
      const validRanges = fn.ranges.filter((r) => r.endOffset > r.startOffset);
      if (validRanges.length === 0) continue;
      const fnKey = `${validRanges[0].startOffset}:${validRanges[0].endOffset}`;
      const wasExecuted = Boolean(existing.fnMap.get(fnKey));
      const isExecuted = Boolean(fn.ranges[0] && fn.ranges[0].count > 0);
      existing.fnMap.set(fnKey, wasExecuted || isExecuted);
      for (const r of validRanges) existing.ranges.push(r);
    }
    byChunk.set(chunkName, existing);
  }

  const assetsDir = findMatchingAssetsDir(new Set(byChunk.keys()));
  let diskAppJsFiles: string[] = [];
  if (assetsDir) {
    try {
      diskAppJsFiles = fs.readdirSync(assetsDir).filter((f) => f.endsWith('.js') && !/^vendor-/i.test(f));
    } catch {
      diskAppJsFiles = [];
    }
  }

  const chunks: JsChunkCoverageEntry[] = [];
  const seenChunks = new Set<string>();

  for (const [chunkName, info] of byChunk.entries()) {
    seenChunks.add(chunkName);
    const usedBytes = Math.min(info.totalBytes, mergeByteRanges(info.ranges));
    const category: 'app' | 'vendor' = /^vendor-/i.test(chunkName) ? 'vendor' : 'app';
    const coveragePct = info.totalBytes > 0 ? Number(((usedBytes / info.totalBytes) * 100).toFixed(2)) : 0;
    const totalFunctions = info.fnMap.size;
    let executedFunctions = 0;
    for (const hit of info.fnMap.values()) {
      if (hit) executedFunctions += 1;
    }
    const functionCoveragePct = totalFunctions > 0 ? Number(((executedFunctions / totalFunctions) * 100).toFixed(2)) : 0;
    chunks.push({
      chunk: chunkName,
      url: info.url,
      category,
      loaded: true,
      usedBytes,
      totalBytes: info.totalBytes,
      coveragePct,
      executedFunctions,
      totalFunctions,
      functionCoveragePct,
    });
  }

  for (const diskFile of diskAppJsFiles) {
    if (seenChunks.has(diskFile)) continue;
    let totalBytes = 0;
    if (assetsDir) {
      try {
        totalBytes = fs.statSync(path.join(assetsDir, diskFile)).size;
      } catch {
        totalBytes = 0;
      }
    }
    chunks.push({
      chunk: diskFile,
      url: `/assets/${diskFile}`,
      category: 'app',
      loaded: false,
      usedBytes: 0,
      totalBytes,
      coveragePct: 0,
      executedFunctions: 0,
      totalFunctions: 0,
      functionCoveragePct: 0,
    });
  }

  chunks.sort((a, b) => {
    if (a.category !== b.category) return a.category === 'app' ? -1 : 1;
    return b.totalBytes - a.totalBytes;
  });

  const appChunks = chunks.filter((c) => c.category === 'app');
  const vendorChunks = chunks.filter((c) => c.category === 'vendor');
  const appUsedBytes = appChunks.reduce((s, c) => s + c.usedBytes, 0);
  const appTotalBytes = appChunks.reduce((s, c) => s + c.totalBytes, 0);
  const appExecutedFunctions = appChunks.reduce((s, c) => s + c.executedFunctions, 0);
  const appTotalFunctions = appChunks.reduce((s, c) => s + c.totalFunctions, 0);
  const vendorUsedBytes = vendorChunks.reduce((s, c) => s + c.usedBytes, 0);
  const vendorTotalBytes = vendorChunks.reduce((s, c) => s + c.totalBytes, 0);
  const vendorExecutedFunctions = vendorChunks.reduce((s, c) => s + c.executedFunctions, 0);
  const vendorTotalFunctions = vendorChunks.reduce((s, c) => s + c.totalFunctions, 0);
  const overallUsedBytes = appUsedBytes + vendorUsedBytes;
  const overallTotalBytes = appTotalBytes + vendorTotalBytes;
  const overallExecutedFunctions = appExecutedFunctions + vendorExecutedFunctions;
  const overallTotalFunctions = appTotalFunctions + vendorTotalFunctions;

  const screenChunks = appChunks.filter((c) => SCREEN_CHUNK_RE.test(c.chunk));
  const toLedger = (c: JsChunkCoverageEntry): ScreenChunkLedgerEntry => ({
    chunk: c.chunk,
    loaded: c.loaded,
    coveragePct: c.coveragePct,
    functionCoveragePct: c.functionCoveragePct,
    executedFunctions: c.executedFunctions,
    totalFunctions: c.totalFunctions,
    totalBytes: c.totalBytes,
  });
  const unreachedScreenChunks = screenChunks
    .filter((c) => !c.loaded || c.executedFunctions === 0)
    .sort((a, b) => b.totalBytes - a.totalBytes)
    .map(toLedger);
  const coldScreenChunks = screenChunks
    .filter((c) => c.loaded && c.executedFunctions > 0 && c.coveragePct < 15)
    .sort((a, b) => a.coveragePct - b.coveragePct)
    .map(toLedger);
  const reachedScreenCount = screenChunks.length - unreachedScreenChunks.length;
  const screenChunkHitRate = {
    reached: reachedScreenCount,
    total: screenChunks.length,
    pct: screenChunks.length > 0 ? Number(((reachedScreenCount / screenChunks.length) * 100).toFixed(2)) : 0,
  };

  return {
    appChunksLoaded: appChunks.filter((c) => c.loaded).length,
    appChunksTotalOnDisk: appChunks.length,
    appUsedBytes,
    appTotalBytes,
    appCoveragePct: appTotalBytes > 0 ? Number(((appUsedBytes / appTotalBytes) * 100).toFixed(2)) : 0,
    appExecutedFunctions,
    appTotalFunctions,
    appFunctionCoveragePct:
      appTotalFunctions > 0 ? Number(((appExecutedFunctions / appTotalFunctions) * 100).toFixed(2)) : 0,
    vendorUsedBytes,
    vendorTotalBytes,
    vendorCoveragePct: vendorTotalBytes > 0 ? Number(((vendorUsedBytes / vendorTotalBytes) * 100).toFixed(2)) : 0,
    vendorExecutedFunctions,
    vendorTotalFunctions,
    vendorFunctionCoveragePct:
      vendorTotalFunctions > 0 ? Number(((vendorExecutedFunctions / vendorTotalFunctions) * 100).toFixed(2)) : 0,
    overallUsedBytes,
    overallTotalBytes,
    overallCoveragePct: overallTotalBytes > 0 ? Number(((overallUsedBytes / overallTotalBytes) * 100).toFixed(2)) : 0,
    overallExecutedFunctions,
    overallTotalFunctions,
    overallFunctionCoveragePct:
      overallTotalFunctions > 0
        ? Number(((overallExecutedFunctions / overallTotalFunctions) * 100).toFixed(2))
        : 0,
    screenChunkHitRate,
    unreachedScreenChunks,
    coldScreenChunks,
    chunks,
  };
}

export async function startV8JsCoverage(page: Page): Promise<V8CoverageHandle> {
  let started = false;
  try {
    await page.coverage.startJSCoverage({
      resetOnNavigation: false,
      reportAnonymousScripts: false,
    });
    started = true;
  } catch {
    started = false;
  }

  let stopped = false;
  const stopRaw = async (): Promise<RawV8CoverageEntries> => {
    if (!started || stopped) return [];
    stopped = true;
    try {
      return await page.coverage.stopJSCoverage();
    } catch {
      return [];
    }
  };

  return {
    stopRaw,
    async stop(): Promise<JsCoverageSummary | null> {
      const raw = await stopRaw();
      return summarizeV8JsCoverage([raw]);
    },
  };
}

export async function auditMobileLayoutHealth(
  page: Page,
  scope: Locator,
  scopeName: string,
  collector: MobileEventCollector,
): Promise<ScopeLayoutHealth | null> {
  try {
    const metrics = await scope.evaluate((root) => {
      const vw = window.innerWidth;
      const vh = window.innerHeight;
      const scrollWidth = Math.max(document.documentElement.scrollWidth, document.body?.scrollWidth ?? 0);
      const overflowPx = Math.max(0, Math.round(scrollWidth - vw));
      const nodes = Array.from(
        root.querySelectorAll('button, a[href], [role="button"], [role="tab"], [role="radio"], [role="switch"], select'),
      );
      let totalControls = 0;
      let smallTargetsUnder36 = 0;
      let smallTargetsUnder32 = 0;
      let mediumTargets32To43 = 0;
      let comfortableTargets44Plus = 0;
      const smallestTargetSamples: string[] = [];
      for (const el of nodes) {
        const htmlEl = el as HTMLElement;
        if (htmlEl.hidden || el.closest('.hidden, [hidden], [aria-hidden="true"]')) continue;
        const cs = window.getComputedStyle(htmlEl);
        if (cs.display === 'none' || cs.visibility === 'hidden' || Number(cs.opacity) === 0) continue;
        const rect = htmlEl.getBoundingClientRect();
        if (rect.width < 2 || rect.height < 2) continue;
        totalControls += 1;
        const minDim = Math.min(rect.width, rect.height);
        if (minDim < 36) smallTargetsUnder36 += 1;
        if (minDim < 32) {
          smallTargetsUnder32 += 1;
          if (smallestTargetSamples.length < 4) {
            const label = (
              el.getAttribute('aria-label') ||
              el.getAttribute('data-testid') ||
              htmlEl.innerText ||
              el.tagName
            )
              .replace(/\s+/g, ' ')
              .trim()
              .slice(0, 24);
            smallestTargetSamples.push(`${label} (${Math.round(rect.width)}x${Math.round(rect.height)})`);
          }
        } else if (minDim < 44) {
          mediumTargets32To43 += 1;
        } else {
          comfortableTargets44Plus += 1;
        }
      }
      return {
        viewportWidth: vw,
        viewportHeight: vh,
        scrollWidth,
        overflowPx,
        totalControls,
        smallTargetsUnder36,
        smallTargetsUnder32,
        mediumTargets32To43,
        comfortableTargets44Plus,
        smallestTargetSamples,
      };
    });
    const entry: ScopeLayoutHealth = { scope: scopeName, ...metrics };
    collector.recordLayoutHealth(entry);
    return entry;
  } catch {
    return null;
  }
}

export async function probeInputsAndIme(
  page: Page,
  scope: Locator,
  scopeName: string,
  collector: MobileEventCollector,
  options: { maxInputs?: number; simulateHalfScreenIme?: boolean } = {},
): Promise<void> {
  if (collector.hasScopeEvent('input_and_ime', scopeName)) return;
  collector.markScopeEvent('input_and_ime', scopeName);

  const maxInputs = options.maxInputs ?? 2;
  const simulateHalfScreenIme = options.simulateHalfScreenIme ?? true;
  const candidates = scope.locator(
    'input[type="text"], input[type="search"], input:not([type]), textarea, [contenteditable="true"]',
  );
  const count = await candidates.count().catch(() => 0);
  if (count === 0) return;

  let tested = 0;
  let halfScreenTested = false;
  for (let i = 0; i < count && tested < maxInputs; i += 1) {
    const el = candidates.nth(i);
    if (!(await el.isVisible().catch(() => false))) continue;
    if (!(await el.isEnabled().catch(() => false))) continue;

    const meta = await el
      .evaluate((node) => {
        const htmlEl = node as HTMLInputElement & HTMLTextAreaElement & HTMLElement;
        const label =
          htmlEl.getAttribute('aria-label') ||
          htmlEl.getAttribute('placeholder') ||
          htmlEl.getAttribute('data-testid') ||
          htmlEl.tagName.toLowerCase();
        const isEditable = htmlEl.isContentEditable;
        const original = isEditable ? htmlEl.textContent || '' : htmlEl.value || '';
        return { label: label.slice(0, 32), isEditable, original, readOnly: Boolean(htmlEl.readOnly) };
      })
      .catch(() => null);
    if (!meta || meta.readOnly) continue;

    tested += 1;
    const t0 = Date.now();
    try {
      await el.scrollIntoViewIfNeeded().catch(() => {});
      await el.tap({ timeout: 2_500 });

      const imeResult = await el.evaluate((node) => {
        const htmlEl = node as HTMLInputElement & HTMLTextAreaElement & HTMLElement;
        const sample = '中文IME测试';
        const isEditable = htmlEl.isContentEditable;
        const before = isEditable ? htmlEl.textContent || '' : htmlEl.value || '';

        const setVal = (val: string) => {
          if (isEditable) {
            htmlEl.textContent = val;
          } else {
            const proto = htmlEl.tagName === 'TEXTAREA' ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
            const setter = Object.getOwnPropertyDescriptor(proto, 'value')?.set;
            if (setter) setter.call(htmlEl, val);
            else htmlEl.value = val;
          }
        };

        node.dispatchEvent(new CompositionEvent('compositionstart', { bubbles: true, cancelable: true, data: '' }));
        node.dispatchEvent(new CompositionEvent('compositionupdate', { bubbles: true, cancelable: true, data: 'zhongwen' }));
        setVal(`${before}${sample}`);
        node.dispatchEvent(new InputEvent('input', { bubbles: true, inputType: 'insertCompositionText', data: sample }));
        node.dispatchEvent(new CompositionEvent('compositionend', { bubbles: true, data: sample }));
        node.dispatchEvent(new Event('change', { bubbles: true }));

        const after = isEditable ? htmlEl.textContent || '' : htmlEl.value || '';
        return {
          focused: document.activeElement === node || node.contains(document.activeElement),
          accepted: after.includes(sample),
        };
      });

      let detail = `tap+IME(focused=${imeResult.focused},accepted=${imeResult.accepted})`;
      let ok = imeResult.accepted;

      if (simulateHalfScreenIme && !halfScreenTested) {
        halfScreenTested = true;
        const origVp = page.viewportSize() ?? { width: 390, height: 844 };
        await page.setViewportSize({ width: origVp.width, height: 420 });
        await page.waitForTimeout(100);
        const visCheck = await el
          .evaluate((node) => {
            node.scrollIntoView({ block: 'center', inline: 'nearest' });
            const rect = node.getBoundingClientRect();
            const vh = window.innerHeight;
            return {
              top: Math.round(rect.top),
              bottom: Math.round(rect.bottom),
              vh,
              visibleInHalfScreen: rect.height > 0 && rect.bottom > 0 && rect.top < vh,
            };
          })
          .catch(() => null);
        await page.setViewportSize(origVp);
        await page.waitForTimeout(80);
        if (visCheck) {
          detail += `;halfIME(top=${visCheck.top},bot=${visCheck.bottom},vh=${visCheck.vh},ok=${visCheck.visibleInHalfScreen})`;
          if (!visCheck.visibleInHalfScreen) ok = false;
        }
      }

      await el
        .evaluate((node, orig) => {
          const htmlEl = node as HTMLInputElement & HTMLTextAreaElement & HTMLElement;
          if (htmlEl.isContentEditable) {
            htmlEl.textContent = orig;
          } else {
            const proto = htmlEl.tagName === 'TEXTAREA' ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
            const setter = Object.getOwnPropertyDescriptor(proto, 'value')?.set;
            if (setter) setter.call(htmlEl, orig);
            else htmlEl.value = orig;
          }
          node.dispatchEvent(new Event('input', { bubbles: true }));
          node.dispatchEvent(new Event('change', { bubbles: true }));
          htmlEl.blur?.();
        }, meta.original)
        .catch(() => {});

      collector.record('input_and_ime', scopeName, meta.label, ok ? 'PASS' : 'FAIL', detail, Date.now() - t0);
    } catch (err) {
      const msg = err instanceof Error ? err.message.split('\n')[0] : String(err);
      collector.record('input_and_ime', scopeName, meta.label, 'FAIL', msg.slice(0, 140), Date.now() - t0);
    }
  }
}

export async function probeScrollAndSwipe(
  page: Page,
  scope: Locator,
  scopeName: string,
  collector: MobileEventCollector,
  options: { expectNoBodyLock?: boolean } = {},
): Promise<void> {
  if (collector.hasScopeEvent('scroll_and_swipe', scopeName)) return;
  collector.markScopeEvent('scroll_and_swipe', scopeName);

  const expectNoBodyLock = options.expectNoBodyLock ?? false;
  const t0 = Date.now();
  try {
    const vResult = await scope.evaluate(async (root) => {
      const candidates = [root, ...Array.from(root.querySelectorAll('.scroll-y, [class*="overflow-y-auto"]'))];
      const scroller = candidates.find((el) => {
        const h = el as HTMLElement;
        return h.scrollHeight > h.clientHeight + 40;
      }) as HTMLElement | undefined;

      const bodyStyle = window.getComputedStyle(document.body);
      const bodyLocked = bodyStyle.overflow === 'hidden' || bodyStyle.overflowY === 'hidden';
      const overflowPx = Math.max(0, Math.round(document.documentElement.scrollWidth - window.innerWidth));

      if (!scroller) {
        window.scrollTo(0, 160);
        await new Promise((r) => setTimeout(r, 35));
        const moved = window.scrollY;
        window.scrollTo(0, 0);
        return { found: false, moved, bodyLocked, overflowPx };
      }

      const startTop = scroller.scrollTop;
      const targetTop = Math.min(scroller.scrollHeight - scroller.clientHeight, 320);
      scroller.scrollTop = targetTop;
      await new Promise((r) => setTimeout(r, 35));
      const moved = Math.round(scroller.scrollTop - startTop);
      scroller.scrollTop = startTop;
      return { found: true, moved, bodyLocked, overflowPx };
    });

    const ok = vResult.overflowPx <= 4 && (!vResult.found || vResult.moved !== 0 || !vResult.bodyLocked);
    collector.record(
      'scroll_and_swipe',
      scopeName,
      'vertical-scroll',
      ok ? 'PASS' : 'FAIL',
      `vScroll(scroller=${vResult.found},moved=${vResult.moved}px,spaShellLock=${vResult.bodyLocked},overflow=${vResult.overflowPx}px)`,
      Date.now() - t0,
    );
  } catch (err) {
    const msg = err instanceof Error ? err.message.split('\n')[0] : String(err);
    collector.record('scroll_and_swipe', scopeName, 'vertical-scroll', 'FAIL', msg.slice(0, 140), Date.now() - t0);
  }

  const t1 = Date.now();
  try {
    const stripInfo = await scope.evaluate((root) => {
      const candidates = Array.from(
        root.querySelectorAll('[role="tablist"], [role="radiogroup"], [class*="overflow-x-auto"], [data-testid*="image-grid"]'),
      );
      const target = candidates.find((el) => {
        const htmlEl = el as HTMLElement;
        const cs = window.getComputedStyle(htmlEl);
        if (cs.display === 'none' || cs.visibility === 'hidden') return false;
        const r = htmlEl.getBoundingClientRect();
        return r.width >= 100 && r.height >= 24 && r.top >= 0 && r.top < window.innerHeight;
      }) as HTMLElement | undefined;
      if (!target) return null;
      target.scrollIntoView({ block: 'nearest', inline: 'nearest' });
      const r = target.getBoundingClientRect();
      return {
        label: (target.getAttribute('aria-label') || target.getAttribute('data-testid') || target.getAttribute('role') || target.tagName).slice(0, 28),
        x: Math.round(r.left + r.width * 0.75),
        endX: Math.round(r.left + r.width * 0.25),
        y: Math.round(r.top + r.height / 2),
        scrollable: target.scrollWidth > target.clientWidth + 4,
      };
    });

    if (stripInfo) {
      const cdp = await collector.getCdp(page);
      let via = 'synthetic-touch';
      if (cdp) {
        via = 'cdp-touch';
        await cdp.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x: stripInfo.x, y: stripInfo.y, id: 1 }] });
        for (let s = 1; s <= 4; s += 1) {
          const mx = Math.round(stripInfo.x + ((stripInfo.endX - stripInfo.x) * s) / 4);
          await cdp.send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: [{ x: mx, y: stripInfo.y, id: 1 }] });
          await page.waitForTimeout(18);
        }
        await cdp.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
      } else {
        await page.evaluate(({ x, endX, y }) => {
          const el = document.elementFromPoint(x, y);
          if (!el) return;
          const mk = (tx: number) => new Touch({ identifier: 1, target: el, clientX: tx, clientY: y, pageX: tx, pageY: y });
          el.dispatchEvent(new TouchEvent('touchstart', { bubbles: true, cancelable: true, touches: [mk(x)] }));
          el.dispatchEvent(new TouchEvent('touchmove', { bubbles: true, cancelable: true, touches: [mk(endX)] }));
          el.dispatchEvent(new TouchEvent('touchend', { bubbles: true, cancelable: true, changedTouches: [mk(endX)] }));
        }, stripInfo);
      }
      await page.waitForTimeout(50);
      const overflowPx = await page.evaluate(() => Math.max(0, Math.round(document.documentElement.scrollWidth - window.innerWidth)));
      collector.record(
        'scroll_and_swipe',
        scopeName,
        `swipe:${stripInfo.label}`,
        overflowPx <= 4 ? 'PASS' : 'FAIL',
        `via=${via},scrollable=${stripInfo.scrollable},overflow=${overflowPx}px`,
        Date.now() - t1,
      );
    }
  } catch (err) {
    const msg = err instanceof Error ? err.message.split('\n')[0] : String(err);
    collector.record('scroll_and_swipe', scopeName, 'horizontal-swipe', 'FAIL', msg.slice(0, 140), Date.now() - t1);
  }
}

export async function probeNativeBack(
  page: Page,
  scopeName: string,
  layerLabel: string,
  collector: MobileEventCollector,
  isLayerClosed: (invoked: { method: string; handled: boolean }) => Promise<boolean>,
): Promise<boolean> {
  const t0 = Date.now();
  try {
    const invoked = await page.evaluate(() => {
      const w = window as unknown as {
        __tiebaPrimeNativeBack?: boolean;
        __tiebaPrimeHandleBack?: () => boolean;
      };
      if (typeof w.__tiebaPrimeHandleBack === 'function') {
        const handled = w.__tiebaPrimeHandleBack();
        return { method: '__tiebaPrimeHandleBack', handled: Boolean(handled) };
      }
      window.dispatchEvent(new PopStateEvent('popstate', { state: history.state }));
      return { method: 'popstate-fallback', handled: false };
    });

    await page.waitForTimeout(120);
    let closed = await isLayerClosed(invoked).catch(() => false);
    if (!closed && !invoked.handled && invoked.method !== 'popstate-fallback') {
      await page.evaluate(() => history.back()).catch(() => {});
      await page.waitForTimeout(110);
      closed = await isLayerClosed(invoked).catch(() => false);
    }

    const orphanedBackdrops = await page.evaluate(() =>
      Array.from(document.querySelectorAll('[data-testid*="backdrop"]')).filter((el) => {
        const cs = window.getComputedStyle(el as HTMLElement);
        return cs.display !== 'none' && cs.visibility !== 'hidden' && Number(cs.opacity) > 0;
      }).length,
    );

    const ok = closed && orphanedBackdrops === 0;
    collector.record(
      'native_back',
      scopeName,
      layerLabel,
      ok ? 'PASS' : 'FAIL',
      `method=${invoked.method},handled=${invoked.handled},closed=${closed},orphanedBackdrops=${orphanedBackdrops}`,
      Date.now() - t0,
    );
    return closed;
  } catch (err) {
    const msg = err instanceof Error ? err.message.split('\n')[0] : String(err);
    collector.record('native_back', scopeName, layerLabel, 'FAIL', msg.slice(0, 140), Date.now() - t0);
    return false;
  }
}

export async function probeOrientationRotate(
  page: Page,
  scopeName: string,
  collector: MobileEventCollector,
): Promise<void> {
  if (collector.hasScopeEvent('orientation_rotate', scopeName)) return;
  collector.markScopeEvent('orientation_rotate', scopeName);

  const orig = page.viewportSize() ?? { width: 390, height: 844 };
  const t0 = Date.now();
  const pageErrors: string[] = [];
  const onErr = (err: Error) => pageErrors.push(err.message);
  page.on('pageerror', onErr);

  try {
    await page.setViewportSize({ width: 844, height: 390 });
    await page.waitForTimeout(110);
    const landscape = await page.evaluate(() => {
      const main = Array.from(document.querySelectorAll('main')).find((m) => !m.classList.contains('hidden')) ?? document.body;
      const r = main.getBoundingClientRect();
      return {
        overflowPx: Math.max(0, Math.round(document.documentElement.scrollWidth - window.innerWidth)),
        width: Math.round(r.width),
        height: Math.round(r.height),
      };
    });

    await page.setViewportSize(orig);
    await page.waitForTimeout(100);
    const portrait = await page.evaluate(() => {
      const main = Array.from(document.querySelectorAll('main')).find((m) => !m.classList.contains('hidden')) ?? document.body;
      const r = main.getBoundingClientRect();
      return {
        overflowPx: Math.max(0, Math.round(document.documentElement.scrollWidth - window.innerWidth)),
        width: Math.round(r.width),
        height: Math.round(r.height),
      };
    });

    const ok =
      pageErrors.length === 0 &&
      landscape.overflowPx <= 4 &&
      portrait.overflowPx <= 4 &&
      landscape.width > 100 &&
      landscape.height > 100 &&
      portrait.width > 100 &&
      portrait.height > 100;

    collector.record(
      'orientation_rotate',
      scopeName,
      `${orig.width}x${orig.height}->844x390->${orig.width}x${orig.height}`,
      ok ? 'PASS' : 'FAIL',
      `landscape(${landscape.width}x${landscape.height},ov=${landscape.overflowPx}px),portrait(${portrait.width}x${portrait.height},ov=${portrait.overflowPx}px),errs=${pageErrors.length}`,
      Date.now() - t0,
    );
  } catch (err) {
    await page.setViewportSize(orig).catch(() => {});
    const msg = err instanceof Error ? err.message.split('\n')[0] : String(err);
    collector.record('orientation_rotate', scopeName, 'rotate', 'FAIL', msg.slice(0, 140), Date.now() - t0);
  } finally {
    page.off('pageerror', onErr);
  }
}

export async function probeLongPressContextMenu(
  page: Page,
  scope: Locator,
  scopeName: string,
  collector: MobileEventCollector,
): Promise<void> {
  if (collector.hasScopeEvent('long_press_contextmenu', scopeName)) return;
  collector.markScopeEvent('long_press_contextmenu', scopeName);

  const t0 = Date.now();
  const pageErrors: string[] = [];
  const onErr = (err: Error) => pageErrors.push(err.message);
  page.on('pageerror', onErr);

  try {
    const targetInfo = await scope.evaluate((root) => {
      const candidates = Array.from(root.querySelectorAll('article[data-pid], article, [role="listitem"], li'));
      const el = candidates.find((c) => {
        const htmlEl = c as HTMLElement;
        const cs = window.getComputedStyle(htmlEl);
        if (cs.display === 'none' || cs.visibility === 'hidden') return false;
        const r = htmlEl.getBoundingClientRect();
        return r.width >= 60 && r.height >= 36;
      }) as HTMLElement | undefined;
      if (!el) return null;
      el.scrollIntoView({ block: 'center', inline: 'nearest' });
      const r = el.getBoundingClientRect();
      return {
        label: el.getAttribute('data-pid') ? `floor:${el.getAttribute('data-pid')}` : el.tagName.toLowerCase(),
        x: Math.round(r.left + Math.min(r.width * 0.5, 160)),
        y: Math.round(r.top + Math.min(r.height * 0.4, 48)),
      };
    });

    if (!targetInfo) {
      collector.record('long_press_contextmenu', scopeName, 'none', 'SKIP', 'No article/floor/list item visible', Date.now() - t0);
      return;
    }

    const cdp = await collector.getCdp(page);
    if (cdp) {
      await cdp.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x: targetInfo.x, y: targetInfo.y, id: 1 }] });
      await page.waitForTimeout(350);
      await cdp.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
    }

    const dispatched = await page.evaluate(({ x, y }) => {
      const el = document.elementFromPoint(x, y);
      if (!el) return false;
      el.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: x, clientY: y, button: 2 }));
      return true;
    }, targetInfo);

    await page.waitForTimeout(100);
    await page.keyboard.press('Escape').catch(() => {});

    collector.record(
      'long_press_contextmenu',
      scopeName,
      targetInfo.label,
      pageErrors.length === 0 ? 'PASS' : 'FAIL',
      `touchHold+contextmenu(dispatched=${dispatched},cdp=${Boolean(cdp)},errs=${pageErrors.length})`,
      Date.now() - t0,
    );
  } catch (err) {
    const msg = err instanceof Error ? err.message.split('\n')[0] : String(err);
    collector.record('long_press_contextmenu', scopeName, 'item', 'FAIL', msg.slice(0, 140), Date.now() - t0);
  } finally {
    page.off('pageerror', onErr);
  }
}

export interface CrawlerCandidateControl {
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
  isSelect: boolean;
  isSwitch: boolean;
  isCheckbox: boolean;
  isDisabled: boolean;
  isDestructive: boolean;
  isExternal: boolean;
  isCloser: boolean;
  isAlreadySelected: boolean;
  priority: number;
  repeatGroupKey: string;
}

export interface StateSpaceCrawlConfig {
  deepMode: boolean;
  maxDepth: number;
  maxStates: number;
  maxControlsPerState: number;
  maxRepeatSamples: number;
  maxStatesPerSeed: number;
  maxTimePerSeedMs: number;
}

export function getStateSpaceCrawlConfig(): StateSpaceCrawlConfig {
  const deepMode = process.env.MOBILE_AUDIT_DEEP === '1' || process.env.MOBILE_AUDIT_DEEP === 'true';
  return {
    deepMode,
    maxDepth: Math.max(2, Number(process.env.MOBILE_AUDIT_MAX_DEPTH || (deepMode ? 7 : 5))),
    maxStates: Math.max(10, Number(process.env.MOBILE_AUDIT_MAX_STATES || (deepMode ? 1000 : 180))),
    maxControlsPerState: Math.max(6, Number(process.env.MOBILE_AUDIT_MAX_CONTROLS_PER_STATE || (deepMode ? 40 : 24))),
    maxRepeatSamples: Math.max(1, Number(process.env.MOBILE_AUDIT_MAX_REPEAT || 2)),
    maxStatesPerSeed: Math.max(4, Number(process.env.MOBILE_AUDIT_MAX_STATES_PER_SEED || (deepMode ? 120 : 18))),
    maxTimePerSeedMs: Math.max(
      5_000,
      Number(process.env.MOBILE_AUDIT_MAX_TIME_PER_SEED_MS || (deepMode ? 90_000 : 18_000)),
    ),
  };
}

/**
 * Multi-Level Recursive UI State-Space Crawler.
 * Explores distinct non-overlapping UI screens (pages, sub-pages, tabs, accordions,
 * drawers, bottom sheets, modals, menus, pickers) up to `maxDepth`, enforcing fair
 * per-seed state and time quotas so no single top-level area starves the rest.
 */
export class UiStateSpaceCrawler {
  private readonly cfg: StateSpaceCrawlConfig;
  private readonly seenControlsGlobal = new Set<string>();
  private rotateCount = 0;
  private imeHalfScreenCount = 0;
  private seedStatesVisited = 0;
  private seedDeadlineMs = Number.POSITIVE_INFINITY;
  private seedMaxStates = Number.POSITIVE_INFINITY;
  private seedEnterFn: (() => Promise<boolean>) | null = null;
  hitSeedCap = false;

  constructor(
    private readonly page: Page,
    private readonly collector: MobileEventCollector,
    private readonly records: MobileCoverageControlRecord[],
    cfg?: Partial<StateSpaceCrawlConfig>,
  ) {
    this.cfg = { ...getStateSpaceCrawlConfig(), ...cfg };
  }

  get stateCount(): number {
    return this.collector.stateNodes.size;
  }

  get canExploreMore(): boolean {
    return this.collector.stateNodes.size < this.cfg.maxStates;
  }

  private get canExploreMoreInSeed(): boolean {
    if (!this.canExploreMore) {
      this.hitSeedCap = true;
      return false;
    }
    if (this.seedStatesVisited >= this.seedMaxStates || Date.now() >= this.seedDeadlineMs) {
      this.hitSeedCap = true;
      return false;
    }
    return true;
  }

  beginSeed(enterFn?: () => Promise<boolean>, overrideMaxStates?: number, overrideTimeMs?: number): void {
    this.seedStatesVisited = 0;
    this.seedMaxStates = overrideMaxStates ?? this.cfg.maxStatesPerSeed;
    this.seedDeadlineMs = Date.now() + (overrideTimeMs ?? this.cfg.maxTimePerSeedMs);
    this.seedEnterFn = enterFn ?? null;
  }

  private async resolveActiveSurface(): Promise<{ loc: Locator; isOverlay: boolean }> {
    const surfaceKind = await this.page.evaluate(() => {
      document.querySelectorAll('[data-tp-surface]').forEach((el) => el.removeAttribute('data-tp-surface'));
      const isVis = (el: Element): boolean => {
        const h = el as HTMLElement;
        if (h.hidden || el.closest('.hidden, [hidden], [aria-hidden="true"]')) return false;
        const cs = window.getComputedStyle(h);
        if (cs.display === 'none' || cs.visibility === 'hidden' || Number(cs.opacity) === 0) return false;
        const r = h.getBoundingClientRect();
        return r.width >= 80 && r.height >= 80;
      };
      const overlays = Array.from(
        document.querySelectorAll(
          'dialog[open], [role="dialog"], [role="alertdialog"], [role="menu"], [role="listbox"], aside[aria-label], aside.vv-drawer, aside.fixed',
        ),
      ).filter((el) => isVis(el));
      if (overlays.length > 0) {
        overlays[overlays.length - 1].setAttribute('data-tp-surface', 'overlay');
        return 'overlay' as const;
      }
      const mains = Array.from(document.querySelectorAll('main')).filter((m) => !m.classList.contains('hidden') && isVis(m));
      const target = mains[mains.length - 1] ?? document.body;
      target.setAttribute('data-tp-surface', 'main');
      return 'main' as const;
    });
    return {
      loc: this.page.locator(`[data-tp-surface="${surfaceKind}"]`).first(),
      isOverlay: surfaceKind === 'overlay',
    };
  }

  private async hitTest(target: Locator): Promise<string | null> {
    await target.scrollIntoViewIfNeeded({ timeout: 2_000 }).catch(() => {});
    return target.evaluate((el) => {
      const r = el.getBoundingClientRect();
      if (r.width < 2 || r.height < 2) return '目标尺寸过小或不可见';
      const cx = Math.round(r.left + r.width / 2);
      const cy = Math.round(r.top + r.height / 2);
      if (cx < 0 || cy < 0 || cx >= window.innerWidth || cy >= window.innerHeight) return null;
      const top = document.elementFromPoint(cx, cy);
      if (!top) return null;
      if (top === el || el.contains(top) || top.contains(el)) return null;
      const desc = `<${top.tagName.toLowerCase()} ${(top.textContent || '').replace(/\s+/g, ' ').trim().slice(0, 28)}>`;
      return `被遮挡于 (${cx},${cy}) by ${desc}`;
    });
  }

  private async discoverAndPruneControls(surface: Locator, stampPrefix: string): Promise<CrawlerCandidateControl[]> {
    try {
      if ((await surface.count().catch(() => 0)) === 0) return [];
      return await surface.evaluate(
      (root, args) => {
        const { stampPrefix: prefix, maxRepeat } = args;
        const DESTRUCTIVE =
          /删并封|删帖|删除|移除|清空|解绑|注销|退出登录|退出账号|永久封禁|立即封禁|封禁\s*\d+|解封|停用|撤销|取消关注|放弃|拉黑|恢复默认|导出脱敏|导出全部|发送回复|立即发布|确认提交/;
        const EXTERNAL = /用网页打开|打开网页|查看原图|打开原图|在浏览器打开|打开安装目录|安全软件误报排查/;
        const CLOSER = /^(关闭|关闭助手|关闭档案|关闭弹层|返回|返回上一页|取消|收起|后退|全部设置|我知道了)$/;
        const DEEP_TRIGGER = /更多|高级|编辑|详情|导出|离线存档|顶贴|添加|新增|新建|回复|评论|条回复|档案|资料|筛选|排序|管理|历史对话|长期记忆|助手设置|规则|词库|申诉|日志|巡检|设置/;

        const selector = [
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

        const all = Array.from(root.querySelectorAll(selector));
        const repeatCounts = new Map<string, number>();
        const out: CrawlerCandidateControl[] = [];

        let seq = 0;
        for (const el of all) {
          const h = el as HTMLElement;
          if (h.hidden || el.closest('.hidden, [hidden], [aria-hidden="true"]')) continue;
          const cs = window.getComputedStyle(h);
          if (cs.display === 'none' || cs.visibility === 'hidden' || Number(cs.opacity) === 0) continue;
          const rect = h.getBoundingClientRect();
          if (rect.width < 4 || rect.height < 4) continue;

          const tag = el.tagName.toLowerCase();
          const role = el.getAttribute('role') || (tag === 'input' ? (el as HTMLInputElement).type : tag);
          const text = (h.innerText || '').replace(/\s+/g, ' ').trim().slice(0, 48);
          const ariaLabel = (el.getAttribute('aria-label') || '').trim().slice(0, 48);
          const title = (el.getAttribute('title') || '').trim().slice(0, 40);
          const alt = (el.getAttribute('alt') || '').trim().slice(0, 40);
          const testId = (el.getAttribute('data-testid') || '').trim();
          const href = el.getAttribute('href') || '';
          const label = (text || ariaLabel || title || alt || testId || `<${tag}:${seq}>`).slice(0, 48);
          const classHint = Array.from(el.classList).slice(0, 3).join('.');
          const heading = (
            el.closest('section, article, dialog, aside')?.querySelector('h1, h2, h3, legend')?.textContent || ''
          )
            .replace(/\s+/g, ' ')
            .trim()
            .slice(0, 28);

          const isDisabled = Boolean((el as HTMLButtonElement).disabled || el.getAttribute('aria-disabled') === 'true');
          const isSelect = tag === 'select';
          const isSwitch = role === 'switch';
          const isCheckbox = role === 'checkbox' || (tag === 'input' && ((el as HTMLInputElement).type === 'checkbox' || (el as HTMLInputElement).type === 'radio'));
          const isTabLike = role === 'tab' || role === 'radio';
          const isAlreadySelected =
            el.getAttribute('aria-selected') === 'true' ||
            (isTabLike && el.getAttribute('aria-checked') === 'true') ||
            (el.getAttribute('aria-pressed') === 'true' && role === 'tab');

          const isExternal = EXTERNAL.test(label) || /^https?:\/\//i.test(href);
          const isDestructive = !isTabLike && DESTRUCTIVE.test(label);
          const isCloser = CLOSER.test(label) || testId === 'settings-mobile-back';

          // Smart repeating-list pruning: collapse structurally identical sibling controls
          const listContainer = el.closest('article, li, [role="listitem"]');
          const inList = Boolean(listContainer && listContainer.parentElement && listContainer.parentElement.children.length >= 3);
          const hasImgBadge = Boolean(listContainer?.querySelector('img'));
          const tidNorm = testId.replace(/\d+/g, '#');
          const repeatGroupKey = inList
            ? `${listContainer!.parentElement!.tagName}:${tag}:${role}:${tidNorm}:${classHint}:${hasImgBadge ? 'img' : 'txt'}:${ariaLabel ? ariaLabel.replace(/\d+/g, '#').slice(0, 12) : ''}`
            : '';

          if (repeatGroupKey && !isCloser && !isTabLike) {
            const seenN = repeatCounts.get(repeatGroupKey) ?? 0;
            if (seenN >= maxRepeat) continue;
            repeatCounts.set(repeatGroupKey, seenN + 1);
          }

          const isMediaTrigger =
            el.matches('[data-lightbox], img[role="button"], .image-grid img, figure img, button:has(img)') ||
            testId.includes('image-grid');
          let priority = 3;
          if (isCloser) priority = 6;
          else if (isAlreadySelected) priority = 5;
          else if (el.getAttribute('aria-haspopup') || el.getAttribute('aria-expanded') === 'false' || DEEP_TRIGGER.test(label) || isMediaTrigger) priority = 1;
          else if (isSelect || isSwitch || isCheckbox || isTabLike || tag === 'summary') priority = 2;

          seq += 1;
          const domId = `${prefix}_${seq}`;
          el.setAttribute('data-tp-crawl', domId);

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
            isSelect,
            isSwitch,
            isCheckbox,
            isDisabled,
            isDestructive,
            isExternal,
            isCloser,
            isAlreadySelected,
            priority,
            repeatGroupKey,
          });
        }

        out.sort((a, b) => a.priority - b.priority);
        return out;
      },
      { stampPrefix, maxRepeat: this.cfg.maxRepeatSamples },
    );
    } catch {
      return [];
    }
  }

  private async unwindOnce(
    parentSig: UiStateSignature,
    isOverlayAdded: boolean,
    ctrl?: { isTabLike?: boolean; role?: string; isCheckbox?: boolean },
    afterSig?: UiStateSignature,
  ): Promise<boolean> {
    const scopeName = parentSig.displayName;
    if (isOverlayAdded) {
      return probeNativeBack(this.page, scopeName, `unwind:${parentSig.displayName}`, this.collector, async () => {
        const cur = await computeUiStateFingerprint(this.page);
        return cur.overlayStack.length <= parentSig.overlayStack.length;
      });
    }
    const beforeBack = await computeUiStateFingerprint(this.page);
    // The control already dismissed the parent overlay (e.g. Save/Cancel inside a modal) — nothing left to unwind via Back
    if (beforeBack.overlayStack.length < parentSig.overlayStack.length) {
      return false;
    }
    const tapStayedOnSameScreen = Boolean(
      afterSig &&
        afterSig.route === parentSig.route &&
        afterSig.mainLabel === parentSig.mainLabel &&
        afterSig.overlayStack.length <= parentSig.overlayStack.length,
    );
    const isInPageToggle =
      tapStayedOnSameScreen &&
      Boolean(ctrl && (ctrl.isTabLike || ctrl.role === 'tab' || ctrl.role === 'radio' || ctrl.role === 'switch' || ctrl.isCheckbox));
    // Pure in-page tab/radio/switch without an overlay or route push is never expected to unwind via native Back
    if (isInPageToggle && beforeBack.overlayStack.length <= parentSig.overlayStack.length) {
      return false;
    }

    const routeChanged = beforeBack.route !== parentSig.route || beforeBack.mainLabel !== parentSig.mainLabel;
    const bk = this.page
      .locator('button[data-testid="settings-mobile-back"]:visible, header:visible button[aria-label*="返回"], main:not(.hidden) button:has-text("返回"):visible')
      .first();
    const hasSubpageBackBtn = await bk.isVisible().catch(() => false);

    const closed = await probeNativeBack(this.page, scopeName, `back:${parentSig.displayName}`, this.collector, async (invoked) => {
      const cur = await computeUiStateFingerprint(this.page);
      // Always strict: overlays must never grow/stick
      if (cur.overlayStack.length > beforeBack.overlayStack.length) return false;
      if (cur.hash === parentSig.hash || cur.overlayStack.length < beforeBack.overlayStack.length) return true;
      // Back genuinely handled and navigated cleanly to a prior valid root/screen with 0 stuck overlays
      if (
        invoked.handled &&
        cur.hash !== beforeBack.hash &&
        cur.overlayStack.length <= Math.min(beforeBack.overlayStack.length, parentSig.overlayStack.length) &&
        Boolean(cur.mainLabel)
      ) {
        return true;
      }
      // Inline button on root with no route push, no subpage back button, and nothing on back stack to pop
      if (!routeChanged && !hasSubpageBackBtn && !invoked.handled && cur.overlayStack.length === 0) {
        return true;
      }
      return false;
    });
    if (closed) return true;
    // Fallback to visible back button inside active header/main
    if (await bk.isVisible().catch(() => false)) {
      await bk.click({ force: true, timeout: 2_000 }).catch(() => {});
      await this.page.waitForTimeout(120);
      const cur = await computeUiStateFingerprint(this.page);
      return cur.hash === parentSig.hash;
    }
    return false;
  }

  /**
   * Explore the current screen state recursively (depth up to `maxDepth`),
   * bounded by the active seed's fair state/time budget.
   */
  async exploreState(
    depth: number,
    breadcrumb: string[],
    restoreToSelf?: () => Promise<void>,
  ): Promise<void> {
    if (depth > this.cfg.maxDepth || !this.canExploreMoreInSeed) return;

    const sig = await computeUiStateFingerprint(this.page);
    if (this.collector.stateNodes.has(sig.hash)) return;

    this.seedStatesVisited += 1;

    const { loc: surface, isOverlay } = await this.resolveActiveSurface();
    const layout = await auditMobileLayoutHealth(this.page, surface, `${sig.displayName} [${sig.hash}]`, this.collector);

    const node: UiStateNode = {
      hash: sig.hash,
      displayName: sig.displayName,
      depth,
      breadcrumb: [...breadcrumb],
      route: sig.route,
      mainLabel: sig.mainLabel,
      overlayStack: sig.overlayStack,
      activeSelections: sig.activeSelections,
      headings: sig.headings,
      controlsDiscovered: 0,
      controlsAudited: 0,
      pass: 0,
      guarded: 0,
      dead: 0,
      error: 0,
      overflowPx: layout?.overflowPx ?? 0,
      smallTargetsUnder36: layout?.smallTargetsUnder36 ?? 0,
    };
    this.collector.registerStateNode(node);

    console.log(`[crawl d=${depth} #${this.stateCount}] ${sig.displayName} (${sig.hash}) :: ${breadcrumb.join(' -> ')}`);

    // Run targeted mobile event-matrix checks on this distinct state
    await probeScrollAndSwipe(this.page, surface, sig.displayName, this.collector, { expectNoBodyLock: !isOverlay });
    if (this.imeHalfScreenCount < 6) {
      const prevLen = this.collector.events.length;
      await probeInputsAndIme(this.page, surface, sig.displayName, this.collector, {
        maxInputs: 1,
        simulateHalfScreenIme: true,
      });
      if (this.collector.events.length > prevLen) this.imeHalfScreenCount += 1;
    } else {
      await probeInputsAndIme(this.page, surface, sig.displayName, this.collector, {
        maxInputs: 1,
        simulateHalfScreenIme: false,
      });
    }
    if (/home|forum|thread|首页|吧/.test(sig.displayName) && depth <= 2) {
      await probeLongPressContextMenu(this.page, surface, sig.displayName, this.collector);
    }
    if (this.rotateCount < 6 && (depth <= 1 || isOverlay || /thread|settings|rules|profile|assistant/i.test(sig.displayName))) {
      this.rotateCount += 1;
      await probeOrientationRotate(this.page, sig.displayName, this.collector);
    }

    const stampPrefix = `c${depth}_${sig.hash}`;
    const freshSurface = await this.resolveActiveSurface();
    const candidates = await this.discoverAndPruneControls(freshSurface.loc, stampPrefix);
    node.controlsDiscovered = candidates.length;

    let auditedHere = 0;
    let consecutiveRestoreFailures = 0;
    for (const ctrl of candidates) {
      if (auditedHere >= this.cfg.maxControlsPerState) break;
      if (Date.now() >= this.seedDeadlineMs || !this.canExploreMore) break;
      if (ctrl.isDisabled || ctrl.isCloser || ctrl.isAlreadySelected) continue;

      const dedupeKey = `${sig.hash}|${ctrl.tag}|${ctrl.role}|${ctrl.testId || ctrl.label}`;
      if (this.seenControlsGlobal.has(dedupeKey)) continue;
      this.seenControlsGlobal.add(dedupeKey);

      const target = this.page.locator(`[data-tp-crawl="${ctrl.domId}"]`).first();
      if ((await target.count().catch(() => 0)) === 0) continue;
      if (!(await target.isVisible().catch(() => false))) continue;

      auditedHere += 1;
      node.controlsAudited += 1;

      const hitErr = await this.hitTest(target).catch((e) => String(e));
      if (hitErr) {
        node.error += 1;
        this.records.push({
          route: `${sig.displayName} (d=${depth})`,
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
          status: 'ERROR',
          reaction: '',
          note: hitErr,
        });
        this.collector.record('tap', sig.displayName, ctrl.label, 'FAIL', hitErr);
        continue;
      }

      if (ctrl.isDestructive || ctrl.isExternal) {
        node.guarded += 1;
        this.records.push({
          route: `${sig.displayName} (d=${depth})`,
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
          status: 'GUARDED',
          reaction: ctrl.isExternal ? 'guard:external' : 'guard:destructive',
          note: 'Visible & hit-tested cleanly; destructive/external action guarded',
        });
        continue;
      }

      if (ctrl.isSelect) {
        try {
          const opts = await target.evaluate((el) => {
            const s = el as HTMLSelectElement;
            return { current: s.value, values: Array.from(s.options).filter((o) => !o.disabled).map((o) => o.value) };
          });
          const nextVal = opts.values.find((v) => v !== opts.current);
          if (!nextVal) {
            node.guarded += 1;
            this.collector.record('value_change', sig.displayName, ctrl.label, 'SKIP', 'single-option select');
            continue;
          }
          await target.selectOption(nextVal, { timeout: 3_000 });
          await this.page.waitForTimeout(110);
          node.pass += 1;
          this.records.push({
            route: `${sig.displayName} (d=${depth})`,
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
            status: 'PASS',
            reaction: `select:${opts.current}->${nextVal}`,
            note: '',
          });
          this.collector.record('value_change', sig.displayName, ctrl.label, 'PASS', `select ${opts.current}->${nextVal}`);
          await target.selectOption(opts.current, { timeout: 2_000 }).catch(() => {});
          await this.page.waitForTimeout(60);
        } catch (err) {
          const msg = err instanceof Error ? err.message.split('\n')[0] : String(err);
          node.error += 1;
          this.collector.record('value_change', sig.displayName, ctrl.label, 'FAIL', msg.slice(0, 140));
        }
        continue;
      }

      const beforeDomSig = await this.page
        .evaluate(() => {
          const vals = Array.from(document.querySelectorAll('input, textarea'))
            .map((e) => (e as HTMLInputElement | HTMLTextAreaElement).value || '')
            .join('|');
          return `${document.body.innerHTML.length}:${vals.length}:${vals}`;
        })
        .catch(() => '0:0:');
      const beforeAria = await target
        .evaluate((el) => {
          const checked = 'checked' in el ? String(Boolean((el as HTMLInputElement).checked)) : '';
          return `${el.getAttribute('aria-pressed')}|${el.getAttribute('aria-checked')}|${el.getAttribute('aria-expanded')}|${el.getAttribute('aria-selected')}|${checked}`;
        })
        .catch(() => '');
      const beforeActive = await this.page
        .evaluate(() => {
          const a = document.activeElement;
          return a ? `${a.tagName}:${a.id}:${a.getAttribute('placeholder') ?? ''}` : '';
        })
        .catch(() => '');

      try {
        await target.tap({ timeout: 3_000 });
        await this.page.waitForTimeout(130);
        const afterSig = await computeUiStateFingerprint(this.page);
        const afterDomSig = await this.page
          .evaluate(() => {
            const vals = Array.from(document.querySelectorAll('input, textarea'))
              .map((e) => (e as HTMLInputElement | HTMLTextAreaElement).value || '')
              .join('|');
            return `${document.body.innerHTML.length}:${vals.length}:${vals}`;
          })
          .catch(() => '0:0:');
        const afterAria = (await target.count().catch(() => 0))
          ? await target
              .evaluate((el) => {
                const checked = 'checked' in el ? String(Boolean((el as HTMLInputElement).checked)) : '';
                return `${el.getAttribute('aria-pressed')}|${el.getAttribute('aria-checked')}|${el.getAttribute('aria-expanded')}|${el.getAttribute('aria-selected')}|${checked}`;
              })
              .catch(() => '')
          : '';
        const afterActive = await this.page
          .evaluate(() => {
            const a = document.activeElement;
            return a ? `${a.tagName}:${a.id}:${a.getAttribute('placeholder') ?? ''}` : '';
          })
          .catch(() => '');

        const stateChanged = afterSig.hash !== sig.hash;
        const overlayAdded = afterSig.overlayStack.length > sig.overlayStack.length;
        const ariaChanged = beforeAria !== afterAria || (afterActive !== beforeActive && (afterActive.startsWith('INPUT:') || afterActive.startsWith('TEXTAREA:')));
        const domChanged = beforeDomSig !== afterDomSig;

        if (stateChanged || ariaChanged || domChanged) {
          node.pass += 1;
          const bHtml = Number(beforeDomSig.split(':')[0] || 0);
          const aHtml = Number(afterDomSig.split(':')[0] || 0);
          const reaction = stateChanged
            ? `state:${sig.hash}->${afterSig.hash}${overlayAdded ? ' (+overlay)' : ''}`
            : ariaChanged
              ? `aria:${beforeAria}->${afterAria}`
              : beforeDomSig.split(':').slice(2).join(':') !== afterDomSig.split(':').slice(2).join(':')
                ? 'input:value-changed'
                : `domΔ:${aHtml - bHtml}`;
          this.records.push({
            route: `${sig.displayName} (d=${depth})`,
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
            status: 'PASS',
            reaction,
            note: '',
          });
          this.collector.record('tap', sig.displayName, ctrl.label, 'PASS', reaction);

          if (ctrl.isSwitch || ctrl.isCheckbox || ctrl.role === 'radio') {
            this.collector.record('value_change', sig.displayName, ctrl.label, ariaChanged || domChanged || stateChanged ? 'PASS' : 'FAIL', `toggle(${ctrl.role})`);
            if (!stateChanged && ctrl.role !== 'radio' && (await target.isVisible().catch(() => false))) {
              await target.tap({ timeout: 2_000 }).catch(() => {});
              await this.page.waitForTimeout(80);
            }
          }

          if (stateChanged) {
            this.collector.recordStateEdge({
              fromHash: sig.hash,
              toHash: afterSig.hash,
              viaLabel: ctrl.label,
              viaTestId: ctrl.testId,
              depth: depth + 1,
            });
            if (overlayAdded) {
              this.collector.record('overlay_lifecycle', sig.displayName, `${ctrl.label} -> ${afterSig.overlayStack[afterSig.overlayStack.length - 1]}`, 'PASS', `opened at depth ${depth + 1}`);
            }

            if (!this.collector.stateNodes.has(afterSig.hash) && depth < this.cfg.maxDepth && this.canExploreMoreInSeed) {
              await this.exploreState(depth + 1, [...breadcrumb, ctrl.label], restoreToSelf);
            }

            // Unwind cleanly back to parent state `sig`
            let cur = await computeUiStateFingerprint(this.page);
            if (cur.hash !== sig.hash) {
              const unwound = await this.unwindOnce(sig, overlayAdded, ctrl, afterSig);
              if (overlayAdded) {
                this.collector.record('overlay_lifecycle', sig.displayName, `close:${ctrl.label}`, unwound ? 'PASS' : 'FAIL', unwound ? 'cleanly unwound' : 'overlay stuck');
              }
              cur = await computeUiStateFingerprint(this.page);
            }
            if (cur.hash !== sig.hash && restoreToSelf) {
              await restoreToSelf().catch(() => {});
              await this.page.waitForTimeout(120);
              cur = await computeUiStateFingerprint(this.page);
            }
            if (cur.hash !== sig.hash && depth === 0 && this.seedEnterFn) {
              await this.seedEnterFn().catch(() => {});
              await this.page.waitForTimeout(140);
              cur = await computeUiStateFingerprint(this.page);
            }
            if (cur.hash === sig.hash) {
              consecutiveRestoreFailures = 0;
            } else {
              consecutiveRestoreFailures += 1;
              if (consecutiveRestoreFailures >= 2 || depth > 0) {
                break;
              }
            }
          }
        } else {
          node.dead += 1;
          this.records.push({
            route: `${sig.displayName} (d=${depth})`,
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
            status: 'DEAD',
            reaction: 'none',
            note: '点击后零可观测状态/DOM/aria变化',
          });
          this.collector.record('tap', sig.displayName, ctrl.label, 'FAIL', 'dead control: no reaction');
        }
      } catch (err) {
        const msg = err instanceof Error ? err.message.split('\n')[0] : String(err);
        node.error += 1;
        this.records.push({
          route: `${sig.displayName} (d=${depth})`,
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
          status: 'ERROR',
          reaction: '',
          note: `交互异常: ${msg.slice(0, 120)}`,
        });
        this.collector.record('tap', sig.displayName, ctrl.label, 'FAIL', msg.slice(0, 120));
      }
    }
  }
}

function escapeMd(text: string): string {
  return (text || '-').replace(/\|/g, '\\|').replace(/\r?\n/g, ' ').trim() || '-';
}

function fmtBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes}B`;
  return `${(bytes / 1024).toFixed(1)}KB`;
}

export interface MobileCoverageReportPayload {
  projectName: string;
  viewport: { width: number; height: number } | null;
  durationMs: number;
  stateSpace: {
    distinctStates: number;
    totalEdges: number;
    maxDepthReached: number;
    frontierExhausted: boolean;
    nodes: UiStateNode[];
    edges: UiStateEdge[];
  };
  controls: {
    discovered: number;
    exercised: number;
    pass: number;
    guarded: number;
    dead: number;
    error: number;
    coveragePct: number;
    healthyPct: number;
  };
  eventMatrix: ReturnType<MobileEventCollector['summarizeByEventType']>;
  events: MobileEventRecord[];
  layoutHealth: ScopeLayoutHealth[];
  screenChunkHitRate: { reached: number; total: number; pct: number } | null;
  unreachedScreenChunks: ScreenChunkLedgerEntry[];
  coldScreenChunks: ScreenChunkLedgerEntry[];
  v8JsCoverage: JsCoverageSummary | null;
  astInventory: UiAstInventory | null;
  runtimeEventCoverage: RuntimeEventCoverageSummary | null;
  bugs: Array<{
    kind: 'ERROR_CONTROL' | 'DEAD_CONTROL' | 'FAILED_EVENT';
    scope: string;
    target: string;
    detail: string;
  }>;
}

export async function captureRuntimeEventSnapshot(page: Page): Promise<RuntimeEventSnapshot | null> {
  try {
    return await page.evaluate(() => {
      const tracer = (window as unknown as { __tpEventTrace?: { snapshot?: () => RuntimeEventSnapshot } }).__tpEventTrace;
      return tracer?.snapshot ? tracer.snapshot() : null;
    });
  } catch {
    return null;
  }
}

export function mergeRuntimeEventSnapshots(
  snapshots: Array<RuntimeEventSnapshot | null | undefined>,
): RuntimeEventSnapshot {
  const firedByType: Record<string, number> = {};
  const listenerRegistrationsByType: Record<string, number> = {};
  const uniqueTargetsByType: Record<string, number> = {};
  let totalFiredEvents = 0;
  const errors: RuntimeEventError[] = [];

  for (const snap of snapshots) {
    if (!snap) continue;
    for (const [k, v] of Object.entries(snap.firedByType || {})) {
      firedByType[k] = (firedByType[k] || 0) + (Number(v) || 0);
    }
    for (const [k, v] of Object.entries(snap.listenerRegistrationsByType || {})) {
      listenerRegistrationsByType[k] = (listenerRegistrationsByType[k] || 0) + (Number(v) || 0);
    }
    for (const [k, v] of Object.entries(snap.uniqueTargetsByType || {})) {
      uniqueTargetsByType[k] = (uniqueTargetsByType[k] || 0) + (Number(v) || 0);
    }
    totalFiredEvents += Number(snap.totalFiredEvents) || 0;
    if (Array.isArray(snap.errors)) {
      errors.push(...snap.errors);
    }
  }

  return {
    firedByType,
    listenerRegistrationsByType,
    uniqueTargetsByType,
    totalFiredEvents,
    errors,
  };
}

/**
 * Fast (~1s) deterministic probe for rare real-world DOM/window events revealed by AST inventory.
 * Non-destructive: restores visibilityState, avoids breaking real loaded images, and records
 * any handler exceptions discovered during synthetic dispatch.
 */
export async function runBlindSpotEventProbes(
  page: Page,
  collector?: MobileEventCollector | null,
): Promise<Array<{ event: string; ok: boolean; detail: string }>> {
  const results = await page.evaluate(() => {
    const out: Array<{ event: string; ok: boolean; detail: string }> = [];
    const runProbe = (name: string, fn: () => string) => {
      try {
        const detail = fn();
        out.push({ event: name, ok: true, detail });
      } catch (err) {
        out.push({ event: name, ok: false, detail: err instanceof Error ? err.message : String(err) });
      }
    };

    runProbe('visibilitychange', () => {
      const origDesc = Object.getOwnPropertyDescriptor(document, 'visibilityState');
      const origHidden = Object.getOwnPropertyDescriptor(document, 'hidden');
      try {
        Object.defineProperty(document, 'visibilityState', { configurable: true, get: () => 'hidden' });
        Object.defineProperty(document, 'hidden', { configurable: true, get: () => true });
        document.dispatchEvent(new Event('visibilitychange'));
        Object.defineProperty(document, 'visibilityState', { configurable: true, get: () => 'visible' });
        Object.defineProperty(document, 'hidden', { configurable: true, get: () => false });
        document.dispatchEvent(new Event('visibilitychange'));
      } finally {
        if (origDesc) Object.defineProperty(document, 'visibilityState', origDesc);
        else delete (document as unknown as Record<string, unknown>).visibilityState;
        if (origHidden) Object.defineProperty(document, 'hidden', origHidden);
        else delete (document as unknown as Record<string, unknown>).hidden;
      }
      return 'hidden->visible dispatched';
    });

    runProbe('offline/online', () => {
      window.dispatchEvent(new Event('offline'));
      window.dispatchEvent(new Event('online'));
      return 'offline->online dispatched';
    });

    runProbe('pageshow', () => {
      let ev: Event;
      try {
        ev = new PageTransitionEvent('pageshow', { persisted: true });
      } catch {
        ev = new Event('pageshow');
      }
      window.dispatchEvent(ev);
      return 'pageshow dispatched';
    });

    runProbe('paste', () => {
      const target =
        (document.activeElement instanceof HTMLInputElement || document.activeElement instanceof HTMLTextAreaElement
          ? document.activeElement
          : null) ||
        document.querySelector('input:not([type="hidden"]), textarea') ||
        document.body;
      let ev: Event;
      try {
        ev = new ClipboardEvent('paste', { bubbles: true, cancelable: true });
      } catch {
        ev = new Event('paste', { bubbles: true, cancelable: true });
      }
      target.dispatchEvent(ev);
      return `paste dispatched on <${target.tagName.toLowerCase()}>`;
    });

    runProbe('cancel', () => {
      const openDialog = document.querySelector('dialog[open]');
      if (openDialog) {
        openDialog.dispatchEvent(new Event('cancel', { cancelable: true }));
        return 'cancel dispatched on open dialog';
      }
      const tempDlg = document.createElement('dialog');
      tempDlg.setAttribute('aria-hidden', 'true');
      tempDlg.style.display = 'none';
      document.body.appendChild(tempDlg);
      try {
        tempDlg.dispatchEvent(new Event('cancel', { cancelable: true }));
      } finally {
        tempDlg.remove();
      }
      return 'cancel dispatched on transient dialog';
    });

    runProbe('pointercancel/touchcancel', () => {
      const stage =
        document.querySelector('main:not(.hidden) article, main:not(.hidden) button, main:not(.hidden)') ||
        document.body;
      try {
        stage.dispatchEvent(new PointerEvent('pointercancel', { bubbles: true, cancelable: true }));
      } catch {
        stage.dispatchEvent(new Event('pointercancel', { bubbles: true, cancelable: true }));
      }
      try {
        stage.dispatchEvent(new TouchEvent('touchcancel', { bubbles: true, cancelable: true }));
      } catch {
        stage.dispatchEvent(new Event('touchcancel', { bubbles: true, cancelable: true }));
      }
      return `pointercancel+touchcancel on <${stage.tagName.toLowerCase()}>`;
    });

    runProbe('tiebaprime:deep-link', () => {
      window.dispatchEvent(
        new CustomEvent('tiebaprime:deep-link', {
          detail: { raw: 'tiebaprime://probe', source: 'e2e' },
        }),
      );
      return 'custom deep-link dispatched';
    });

    runProbe('img:error', () => {
      const tempImg = document.createElement('img');
      tempImg.setAttribute('aria-hidden', 'true');
      tempImg.style.display = 'none';
      tempImg.width = 0;
      tempImg.height = 0;
      document.body.appendChild(tempImg);
      try {
        tempImg.dispatchEvent(new Event('error', { bubbles: false }));
      } finally {
        tempImg.remove();
      }
      return 'non-destructive img error dispatched';
    });

    return out;
  });

  if (collector) {
    for (const r of results) {
      collector.record('overlay_lifecycle', 'blind-spot-probe', r.event, r.ok ? 'PASS' : 'FAIL', r.detail);
    }
  }
  return results;
}

export function writeMobileCoverageReports(
  artifactsDir: string,
  projectName: string,
  viewport: { width: number; height: number } | null,
  records: MobileCoverageControlRecord[],
  collector: MobileEventCollector,
  v8JsCoverage: JsCoverageSummary | null,
  durationMs: number,
  options?: {
    frontierExhausted?: boolean;
    astInventory?: UiAstInventory | null;
    runtimeEventCoverage?: RuntimeEventCoverageSummary | null;
  },
): { mdPath: string; jsonPath: string; payload: MobileCoverageReportPayload } {
  const nodes = Array.from(collector.stateNodes.values());
  const edges = collector.stateEdges;

  const discovered = records.length;
  const pass = records.filter((r) => r.status === 'PASS').length;
  const guarded = records.filter((r) => r.status === 'GUARDED').length;
  const dead = records.filter((r) => r.status === 'DEAD').length;
  const error = records.filter((r) => r.status === 'ERROR').length;
  const exercised = pass + guarded + dead + error;
  const coveragePct = discovered > 0 ? Number(((exercised / discovered) * 100).toFixed(2)) : 0;
  const healthyPct = discovered > 0 ? Number((((pass + guarded) / discovered) * 100).toFixed(2)) : 0;

  const eventMatrix = collector.summarizeByEventType();

  const bugs: MobileCoverageReportPayload['bugs'] = [];
  for (const r of records) {
    if (r.status === 'ERROR') {
      bugs.push({
        kind: 'ERROR_CONTROL',
        scope: r.route,
        target: `<${r.tag} role="${r.role}"> ${r.label}${r.testId ? ` [${r.testId}]` : ''}`,
        detail: r.note || r.reaction,
      });
    } else if (r.status === 'DEAD') {
      bugs.push({
        kind: 'DEAD_CONTROL',
        scope: r.route,
        target: `<${r.tag} role="${r.role}"> ${r.label}${r.testId ? ` [${r.testId}]` : ''}`,
        detail: r.note || r.reaction,
      });
    }
  }
  for (const ev of collector.events) {
    if (ev.status === 'FAIL') {
      bugs.push({
        kind: 'FAILED_EVENT',
        scope: ev.scope,
        target: `${ev.eventType} :: ${ev.target}`,
        detail: ev.detail,
      });
    }
  }

  const payload: MobileCoverageReportPayload = {
    projectName,
    viewport,
    durationMs,
    stateSpace: {
      distinctStates: nodes.length,
      totalEdges: edges.length,
      maxDepthReached: collector.maxDepthReached,
      frontierExhausted: Boolean(options?.frontierExhausted),
      nodes,
      edges,
    },
    controls: { discovered, exercised, pass, guarded, dead, error, coveragePct, healthyPct },
    eventMatrix,
    events: collector.events,
    layoutHealth: collector.layoutHealth,
    screenChunkHitRate: v8JsCoverage?.screenChunkHitRate ?? null,
    unreachedScreenChunks: v8JsCoverage?.unreachedScreenChunks ?? [],
    coldScreenChunks: v8JsCoverage?.coldScreenChunks ?? [],
    v8JsCoverage,
    astInventory: options?.astInventory ?? null,
    runtimeEventCoverage: options?.runtimeEventCoverage ?? null,
    bugs,
  };

  const overflowScopes = collector.layoutHealth.filter((s) => s.overflowPx > 1);
  const totalSmall36 = collector.layoutHealth.reduce((s, x) => s + x.smallTargetsUnder36, 0);
  const totalSmall32 = collector.layoutHealth.reduce((s, x) => s + x.smallTargetsUnder32, 0);
  const totalBig = collector.layoutHealth.reduce((s, x) => s + x.comfortableTargets44Plus, 0);

  const lines: string[] = [
    `# Mobile Multi-Level UI State-Space + Event-Matrix + V8 JS Coverage Report (${projectName})`,
    '',
    `- **Project**: \`${projectName}\` (Touch / Mobile, ${viewport ? `${viewport.width}x${viewport.height}` : 'default'})`,
    `- **Duration**: ${(durationMs / 1000).toFixed(2)}s`,
    `- **Distinct UI States Discovered**: **${nodes.length}** screens | **${edges.length}** state transitions | max depth **${collector.maxDepthReached}** | frontierExhausted: **${Boolean(options?.frontierExhausted)}**`,
    `- **Controls Audited**: **${exercised}** (**${pass}** PASS | **${guarded}** GUARDED | **${dead}** DEAD | **${error}** ERROR | **${healthyPct}%** healthy)`,
    `- **Event Matrix Total**: **${collector.events.filter((e) => e.status === 'PASS').length}** PASS | **${collector.events.filter((e) => e.status === 'FAIL').length}** FAIL | **${collector.events.filter((e) => e.status === 'SKIP').length}** SKIP`,
  ];

  if (v8JsCoverage) {
    lines.push(
      `- **Reached Screen Chunks**: **${v8JsCoverage.screenChunkHitRate.reached} / ${v8JsCoverage.screenChunkHitRate.total} (${v8JsCoverage.screenChunkHitRate.pct}%)** (unreached: **${v8JsCoverage.unreachedScreenChunks.length}** | cold <15%: **${v8JsCoverage.coldScreenChunks.length}**)`,
      `- **V8 JS App Coverage (\`/assets/*.js\`, excl. vendor)**: **${v8JsCoverage.appCoveragePct}%** bytes (${fmtBytes(v8JsCoverage.appUsedBytes)} / ${fmtBytes(v8JsCoverage.appTotalBytes)}) | **${v8JsCoverage.appFunctionCoveragePct}%** functions (${v8JsCoverage.appExecutedFunctions}/${v8JsCoverage.appTotalFunctions}) | ${v8JsCoverage.appChunksLoaded}/${v8JsCoverage.appChunksTotalOnDisk} app chunks loaded`,
      `- **V8 JS Vendor Coverage**: **${v8JsCoverage.vendorCoveragePct}%** bytes (${fmtBytes(v8JsCoverage.vendorUsedBytes)} / ${fmtBytes(v8JsCoverage.vendorTotalBytes)}) | **${v8JsCoverage.vendorFunctionCoveragePct}%** functions (${v8JsCoverage.vendorExecutedFunctions}/${v8JsCoverage.vendorTotalFunctions})`,
      `- **V8 JS Overall Coverage**: **${v8JsCoverage.overallCoveragePct}%** bytes (${fmtBytes(v8JsCoverage.overallUsedBytes)} / ${fmtBytes(v8JsCoverage.overallTotalBytes)}) | **${v8JsCoverage.overallFunctionCoveragePct}%** functions (${v8JsCoverage.overallExecutedFunctions}/${v8JsCoverage.overallTotalFunctions})`,
    );
  } else {
    lines.push(`- **V8 JS Coverage**: unavailable`);
  }

  lines.push(
    `- **Layout Health**: ${overflowScopes.length} states with horizontal overflow > 1px | Touch targets: ${totalBig} (>=44px), ${totalSmall36} (<36px), ${totalSmall32} (<32px)`,
    '',
    '## 1. Distinct UI Screen / State-Space Graph Coverage',
    '',
    '| # | Depth | Hash | Distinct Screen State | Breadcrumb Path | Overlays | Ctrls (Aud/Disc) | Overflow | <36px | ERR/DEAD |',
    '| ---: | ---: | --- | --- | --- | --- | ---: | ---: | ---: | ---: |',
  );
  nodes.forEach((n, idx) => {
    lines.push(
      `| ${idx + 1} | d=${n.depth} | \`${n.hash}\` | ${escapeMd(n.displayName)} | ${escapeMd(n.breadcrumb.join(' → '))} | ${escapeMd(n.overlayStack.join(' > ') || '-')} | ${n.controlsAudited}/${n.controlsDiscovered} | ${n.overflowPx}px | ${n.smallTargetsUnder36} | ${n.error}/${n.dead} |`,
    );
  });

  lines.push(
    '',
    '## 2. 8-Category Mobile Event Coverage Matrix',
    '',
    '| Event Category | Tested | PASS | FAIL | SKIP | Pass Rate | Sample Targets |',
    '| --- | ---: | ---: | ---: | ---: | ---: | --- |',
  );
  for (const row of eventMatrix) {
    lines.push(
      `| \`${row.eventType}\` | ${row.tested} | ${row.pass} | ${row.fail} | ${row.skip} | ${row.passRatePct}% | ${escapeMd(row.sampleTargets.join('; '))} |`,
    );
  }

  if (v8JsCoverage) {
    lines.push(
      '',
      '## Unreached / Cold Screen Chunks',
      '',
      `- **Reached Screen Chunks: ${v8JsCoverage.screenChunkHitRate.reached} / ${v8JsCoverage.screenChunkHitRate.total} (${v8JsCoverage.screenChunkHitRate.pct}%)**`,
      '',
      `### Unreached Screen Chunks (0% executed functions: ${v8JsCoverage.unreachedScreenChunks.length})`,
      '',
    );
    if (v8JsCoverage.unreachedScreenChunks.length === 0) {
      lines.push('None — 100% of screen chunks were executed.');
    } else {
      lines.push('| Chunk | Loaded | Total | Byte % | Functions (Exec/Total) |');
      lines.push('| --- | --- | ---: | ---: | ---: |');
      for (const c of v8JsCoverage.unreachedScreenChunks) {
        lines.push(`| \`${c.chunk}\` | ${c.loaded ? 'yes' : 'no'} | ${fmtBytes(c.totalBytes)} | ${c.coveragePct}% | ${c.executedFunctions}/${c.totalFunctions} |`);
      }
    }
    lines.push(
      '',
      `### Cold Screen Chunks (< 15% byte coverage: ${v8JsCoverage.coldScreenChunks.length})`,
      '',
    );
    if (v8JsCoverage.coldScreenChunks.length === 0) {
      lines.push('None.');
    } else {
      lines.push('| Chunk | Byte % | Func % | Functions (Exec/Total) | Total |');
      lines.push('| --- | ---: | ---: | ---: | ---: |');
      for (const c of v8JsCoverage.coldScreenChunks) {
        lines.push(`| \`${c.chunk}\` | ${c.coveragePct}% | ${c.functionCoveragePct}% | ${c.executedFunctions}/${c.totalFunctions} | ${fmtBytes(c.totalBytes)} |`);
      }
    }

    lines.push(
      '',
      '## 3. V8 JS Per-Chunk Execution Coverage (CDP, Flattened Innermost Ranges)',
      '',
      '| Chunk | Category | Loaded | Executed | Total | Byte % | Functions (Exec/Total) | Func % |',
      '| --- | --- | --- | ---: | ---: | ---: | ---: | ---: |',
    );
    for (const c of v8JsCoverage.chunks) {
      lines.push(
        `| \`${c.chunk}\` | ${c.category} | ${c.loaded ? 'yes' : 'no'} | ${fmtBytes(c.usedBytes)} | ${fmtBytes(c.totalBytes)} | ${c.coveragePct}% | ${c.executedFunctions}/${c.totalFunctions} | ${c.functionCoveragePct}% |`,
      );
    }
  }

  lines.push('', `## 4. Real App Bugs Surfaced (${bugs.length})`, '');
  if (bugs.length === 0) {
    lines.push('None.');
  } else {
    lines.push('| Kind | Scope | Target | Detail |');
    lines.push('| --- | --- | --- | --- |');
    for (const b of bugs.slice(0, 120)) {
      lines.push(`| ${b.kind} | ${escapeMd(b.scope)} | ${escapeMd(b.target)} | ${escapeMd(b.detail)} |`);
    }
    if (bugs.length > 120) {
      lines.push(`| ... | ... | ... | (${bugs.length - 120} more in JSON report) |`);
    }
  }
  if (options?.astInventory) {
    lines.push(
      '',
      '## 5. AST Screen Denominator & 38-Type Runtime Event Coverage',
      '',
      renderAstAndEventCoverageMarkdown(
        options.astInventory,
        options.runtimeEventCoverage ?? null,
        nodes.length,
      ),
    );
  }
  lines.push('');

  fs.mkdirSync(artifactsDir, { recursive: true });
  const mdPath = path.join(artifactsDir, 'MOBILE_CONTROL_EVENT_COVERAGE.md');
  const jsonPath = path.join(artifactsDir, 'MOBILE_CONTROL_EVENT_COVERAGE.json');
  fs.writeFileSync(mdPath, lines.join('\n'), 'utf8');
  fs.writeFileSync(jsonPath, JSON.stringify(payload, null, 2), 'utf8');
  return { mdPath, jsonPath, payload };
}
