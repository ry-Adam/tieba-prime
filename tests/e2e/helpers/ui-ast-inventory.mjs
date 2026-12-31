#!/usr/bin/env node
/**
 * Zero-hardcoding UI Screen & Real-Event AST Inventory for tieba-prime.
 *
 * Parses `apps/web/src` with the repository's own `svelte/compiler` (zero extra deps)
 * and provides:
 *   - `analyzeUiAstInventory(repoRoot)`
 *   - `RUNTIME_EVENT_TRACER_INIT_SCRIPT`
 *   - `summarizeRuntimeEventCoverage(astEvents, runtimeSnapshot)`
 *   - `renderAstAndEventCoverageMarkdown(astInventory, runtimeEventSummary, liveStatesCount)`
 *
 * CLI usage:
 *   node tests/e2e/helpers/ui-ast-inventory.mjs --summary
 *   node tests/e2e/helpers/ui-ast-inventory.mjs --json
 *   node tests/e2e/helpers/ui-ast-inventory.mjs --markdown
 */

import fs from 'node:fs';
import path from 'node:path';
import { performance } from 'node:perf_hooks';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';

const DOM_EVENTS = new Set([
  'click', 'dblclick', 'auxclick', 'contextmenu',
  'mousedown', 'mouseup', 'mousemove', 'mouseenter', 'mouseleave', 'mouseover', 'mouseout',
  'pointerdown', 'pointerup', 'pointermove', 'pointercancel', 'pointerenter', 'pointerleave', 'pointerover', 'pointerout', 'gotpointercapture', 'lostpointercapture',
  'touchstart', 'touchend', 'touchmove', 'touchcancel',
  'keydown', 'keyup', 'keypress',
  'input', 'beforeinput', 'change', 'submit', 'reset', 'invalid', 'select',
  'compositionstart', 'compositionupdate', 'compositionend',
  'focus', 'blur', 'focusin', 'focusout',
  'scroll', 'scrollend', 'wheel', 'resize',
  'drag', 'dragstart', 'dragend', 'dragenter', 'dragleave', 'dragover', 'drop',
  'copy', 'cut', 'paste',
  'load', 'error', 'abort', 'unload', 'beforeunload', 'pagehide', 'pageshow',
  'close', 'cancel', 'toggle', 'beforetoggle',
  'animationstart', 'animationend', 'transitionend',
  'popstate', 'hashchange', 'visibilitychange', 'online', 'offline', 'storage', 'message', 'mediaquerychange',
]);

const TRACED_CAPTURE_EVENTS = [
  'click', 'dblclick', 'contextmenu',
  'change', 'input', 'submit',
  'keydown', 'keyup',
  'pointerdown', 'pointermove', 'pointerup', 'pointercancel',
  'touchstart', 'touchmove', 'touchend', 'touchcancel',
  'scroll', 'wheel', 'resize',
  'focusin', 'focusout', 'blur', 'focus',
  'paste', 'copy', 'cut',
  'drop', 'dragover',
  'error', 'load', 'cancel', 'close', 'toggle', 'abort',
  'visibilitychange', 'online', 'offline', 'popstate', 'pageshow',
  'compositionstart', 'compositionupdate', 'compositionend',
  'tiebaprime:deep-link',
];

function walkFiles(dir, predicate, out = []) {
  if (!fs.existsSync(dir)) return out;
  for (const ent of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, ent.name);
    if (ent.isDirectory()) {
      walkFiles(full, predicate, out);
    } else if (predicate(full)) {
      out.push(full);
    }
  }
  return out;
}

function classifySvelteFile(rel) {
  if (rel === 'App.svelte') return 'root';
  if (rel.startsWith('lib/views/')) return 'view';
  if (/(Modal|Dialog|Sheet|Drawer|Lightbox|CommandPalette)\.svelte$/.test(rel)) return 'overlay';
  if (/(Pane|Panel|Section|Tab|Content|Keywords|Appeals|Logs|Admin|Bar|Header|Composer|Picker|Menu)\.svelte$/.test(rel)) {
    return 'pane_or_chrome';
  }
  return 'component';
}

function extractSvelteImports(source) {
  const map = new Map();
  const re = /import\s+([A-Z][A-Za-z0-9_]*)\s+from\s+['"]([^'"]+\.svelte)['"]/g;
  let m;
  while ((m = re.exec(source))) {
    map.set(m[1], m[2]);
  }
  const dynRe = /import\(['"]([^'"]+\.svelte)['"]\)/g;
  const dyns = [];
  while ((m = dynRe.exec(source))) {
    dyns.push(m[1]);
  }
  return { map, dyns };
}

function resolveSvelteImport(webSrc, fromFile, spec) {
  if (spec.startsWith('$lib/')) {
    return path.join(webSrc, 'lib', spec.slice(5));
  }
  return path.resolve(path.dirname(fromFile), spec);
}

function lineOf(src, offset) {
  let line = 1;
  const limit = Math.min(offset, src.length);
  for (let i = 0; i < limit; i++) {
    if (src.charCodeAt(i) === 10) line++;
  }
  return line;
}

function analyzeScreenAst(ast, source) {
  let totalIfBlocks = 0;
  let totalIfBranches = 0;
  let structuralIfBlocks = 0;
  let structuralBranches = 0;
  let overlayTriggers = 0;
  let interactiveControls = 0;
  const usedComponents = new Set();
  const tabGroups = [];
  const modeValuesByVar = new Map();

  function getExprText(node) {
    if (!node || typeof node.start !== 'number' || typeof node.end !== 'number') return '';
    return source.slice(node.start, node.end);
  }

  function hasHeavyContent(frag) {
    let score = 0;
    function scan(n) {
      if (!n || typeof n !== 'object') return;
      if (n.type === 'Component') score += 3;
      if (n.type === 'EachBlock') score += 2;
      if (n.type === 'RegularElement') {
        if (/^(section|article|main|form|table|dialog|aside|nav|ul|ol|fieldset|details)$/.test(n.name)) score += 2;
        else if (/^(div|header|footer|button|input|textarea|select)$/.test(n.name)) score += 1;
      }
      for (const k of Object.keys(n)) {
        const v = n[k];
        if (Array.isArray(v)) v.forEach(scan);
        else if (v && typeof v === 'object' && v.type) scan(v);
      }
    }
    scan(frag);
    return score >= 3;
  }

  function collectTestEnum(testNode) {
    const txt = getExprText(testNode).trim();
    const m = txt.match(/^([a-zA-Z0-9_.]+)\s*===\s*['"]([^'"]+)['"]$/);
    if (m) {
      if (!modeValuesByVar.has(m[1])) modeValuesByVar.set(m[1], new Set());
      modeValuesByVar.get(m[1]).add(m[2]);
    }
  }

  function visit(node, isElseIfChild = false) {
    if (!node || typeof node !== 'object') return;

    if (node.type === 'Component') {
      usedComponents.add(node.name);
      if (/(Modal|Dialog|Sheet|Drawer|Menu|Lightbox|Palette|Popover|Picker)/.test(node.name)) {
        overlayTriggers++;
      }
    }

    if (node.type === 'RegularElement') {
      const tag = node.name;
      if (tag === 'dialog' || tag === 'details') overlayTriggers++;
      const attrs = node.attributes || [];
      for (const a of attrs) {
        if (a.type === 'Attribute' && a.name === 'popover') overlayTriggers++;
      }
      if (/^(button|a|input|select|textarea|summary)$/.test(tag)) {
        interactiveControls++;
      } else {
        for (const a of attrs) {
          if (a.type === 'Attribute' && a.name === 'role') {
            const val = source.slice(a.start, a.end);
            if (/button|tab|switch|checkbox|radio|menuitem/.test(val)) interactiveControls++;
          }
        }
      }
    }

    if (node.type === 'IfBlock' && !isElseIfChild) {
      totalIfBlocks++;
      let branches = 0;
      let heavyBranches = 0;
      let cur = node;
      while (cur && cur.type === 'IfBlock') {
        branches++;
        collectTestEnum(cur.test);
        if (hasHeavyContent(cur.consequent)) heavyBranches++;
        visit(cur.consequent, false);
        if (cur.alternate) {
          const altNodes = cur.alternate.nodes || [];
          if (altNodes.length === 1 && altNodes[0].type === 'IfBlock' && altNodes[0].elseif) {
            cur = altNodes[0];
            continue;
          }
          branches++;
          if (hasHeavyContent(cur.alternate)) heavyBranches++;
          visit(cur.alternate, false);
          cur = null;
        } else {
          cur = null;
        }
      }
      totalIfBranches += branches;
      if (heavyBranches >= 1) {
        structuralIfBlocks++;
        structuralBranches += branches;
      }
      return;
    }

    for (const k of Object.keys(node)) {
      if (k === 'start' || k === 'end' || k === 'type') continue;
      const v = node[k];
      if (Array.isArray(v)) {
        for (const item of v) visit(item, false);
      } else if (v && typeof v === 'object' && v.type) {
        visit(v, false);
      }
    }
  }

  visit(ast.fragment, false);
  for (const [varName, vals] of modeValuesByVar.entries()) {
    if (vals.size >= 2) tabGroups.push({ varName, count: vals.size, values: [...vals] });
  }

  return {
    totalIfBlocks,
    totalIfBranches,
    structuralIfBlocks,
    structuralBranches,
    overlayTriggers,
    interactiveControls,
    usedComponents: [...usedComponents],
    tabGroups,
  };
}

/**
 * Analyze the repository's Svelte UI screens and DOM event bindings directly from AST.
 * Zero hardcoded counts. Runs in <1s.
 */
export function analyzeUiAstInventory(repoRoot = process.cwd()) {
  const started = performance.now();
  const webSrc = path.join(repoRoot, 'apps/web/src');
  const require = createRequire(path.join(repoRoot, 'apps/web/package.json'));
  const svelteCompiler = require('svelte/compiler');

  const isExcluded = (filePath) => {
    const rel = path.relative(webSrc, filePath).replace(/\\/g, '/');
    return rel.startsWith('tests/') || rel.startsWith('lib/types/generated/');
  };

  const allSourceFiles = walkFiles(
    webSrc,
    (p) => /\.(svelte|ts|js)$/.test(p) && !isExcluded(p),
  ).sort();

  const fileData = new Map();
  let parseErrors = 0;

  // Event tracking
  const byType = new Map();
  const byFile = new Map();
  const handlers = [];
  let customComponentCallbackProps = 0;

  const bumpEvent = (eventType, sourceKind, file, line, element) => {
    if (!byType.has(eventType)) {
      byType.set(eventType, { template: 0, listener: 0, files: new Set() });
    }
    const rec = byType.get(eventType);
    rec[sourceKind]++;
    rec.files.add(file);

    if (!byFile.has(file)) {
      byFile.set(file, { total: 0, types: new Map() });
    }
    const fRec = byFile.get(file);
    fRec.total++;
    fRec.types.set(eventType, (fRec.types.get(eventType) || 0) + 1);

    handlers.push({ file, line, source: sourceKind, eventType, element });
  };

  for (const fullPath of allSourceFiles) {
    const rel = path.relative(webSrc, fullPath).replace(/\\/g, '/');
    const src = fs.readFileSync(fullPath, 'utf8');

    // 1. Imperative addEventListener('event', ...) across .svelte/.ts/.js
    const addRe = /addEventListener\(\s*['"]([a-zA-Z0-9_:-]+)['"]/g;
    let m;
    while ((m = addRe.exec(src))) {
      bumpEvent(m[1], 'listener', rel, lineOf(src, m.index), 'addEventListener');
    }

    // 2. Parse .svelte files once for BOTH screen state analysis and template DOM events
    if (!rel.endsWith('.svelte')) continue;

    let ast;
    try {
      ast = svelteCompiler.parse(src, { modern: true });
    } catch {
      parseErrors++;
      continue;
    }

    const { map, dyns } = extractSvelteImports(src);
    const screenStats = analyzeScreenAst(ast, src);
    const children = new Set();
    for (const compName of screenStats.usedComponents) {
      if (map.has(compName)) {
        const target = resolveSvelteImport(webSrc, fullPath, map.get(compName));
        if (fs.existsSync(target)) {
          children.add(path.relative(webSrc, target).replace(/\\/g, '/'));
        }
      }
    }
    for (const d of dyns) {
      const target = resolveSvelteImport(webSrc, fullPath, d);
      if (fs.existsSync(target)) {
        children.add(path.relative(webSrc, target).replace(/\\/g, '/'));
      }
    }

    fileData.set(rel, {
      rel,
      kind: classifySvelteFile(rel),
      children: [...children],
      ...screenStats,
    });

    // Template DOM events & custom component callback props
    const visitEvents = (node) => {
      if (!node || typeof node !== 'object') return;
      const isDomEl =
        node.type === 'RegularElement' ||
        node.type === 'SvelteWindow' ||
        node.type === 'SvelteDocument' ||
        node.type === 'SvelteBody';

      if (isDomEl && Array.isArray(node.attributes)) {
        const elName = node.name || node.type;
        for (const attr of node.attributes) {
          if (attr.type === 'Attribute' && typeof attr.name === 'string' && attr.name.startsWith('on')) {
            const ev = attr.name.slice(2).toLowerCase();
            if (DOM_EVENTS.has(ev)) {
              bumpEvent(ev, 'template', rel, lineOf(src, attr.start), elName);
            }
          } else if (attr.type === 'OnDirective' && typeof attr.name === 'string') {
            bumpEvent(attr.name.toLowerCase(), 'template', rel, lineOf(src, attr.start), elName);
          }
        }
      } else if (node.type === 'Component' && Array.isArray(node.attributes)) {
        for (const attr of node.attributes) {
          if (attr.type === 'Attribute' && /^on[A-Z]/.test(attr.name || '')) {
            customComponentCallbackProps++;
          }
        }
      }

      for (const k of Object.keys(node)) {
        if (k === 'start' || k === 'end' || k === 'type') continue;
        const v = node[k];
        if (Array.isArray(v)) v.forEach(visitEvents);
        else if (v && typeof v === 'object' && v.type) visitEvents(v);
      }
    };
    visitEvents(ast.fragment);
  }

  // Screen state rollups
  const views = [...fileData.values()].filter((d) => d.kind === 'view');
  const overlays = [...fileData.values()].filter((d) => d.kind === 'overlay');
  const panes = [...fileData.values()].filter((d) => d.kind === 'pane_or_chrome');

  const collectSubgraph = (rootRel) => {
    const visited = new Set();
    const stack = [rootRel];
    while (stack.length) {
      const cur = stack.pop();
      if (visited.has(cur) || !fileData.has(cur)) continue;
      visited.add(cur);
      for (const ch of fileData.get(cur).children) stack.push(ch);
    }
    return [...visited].map((r) => fileData.get(r));
  };

  let totalIfBlocks = 0;
  let totalStructuralIfs = 0;
  let totalStructuralBranches = 0;
  let totalStaticControls = 0;
  let totalTabModes = 0;
  let totalOverlayTriggers = 0;

  for (const d of fileData.values()) {
    totalIfBlocks += d.totalIfBlocks;
    totalStructuralIfs += d.structuralIfBlocks;
    totalStructuralBranches += d.structuralBranches;
    totalStaticControls += d.interactiveControls;
    totalOverlayTriggers += d.overlayTriggers;
    for (const tg of d.tabGroups) totalTabModes += tg.count;
  }

  const perView = [];
  let sumSingleLayerStates = 0;
  let sumOverlayAnchoredStates = 0;

  for (const v of views) {
    const sub = collectSubgraph(v.rel);
    const subOverlays = sub.filter((x) => x.kind === 'overlay');
    const subPanes = sub.filter((x) => x.kind === 'pane_or_chrome');
    const subTabs = sub.flatMap((x) => x.tabGroups.map((tg) => ({ file: x.rel, ...tg })));
    const subStructIfs = sub.reduce((a, x) => a + x.structuralIfBlocks, 0);
    const subControls = sub.reduce((a, x) => a + x.interactiveControls, 0);
    const subMenus = sub.reduce((a, x) => a + x.overlayTriggers, 0);

    const primaryTabCount = Math.max(1, subTabs.reduce((acc, t) => acc + t.count, 0));
    const overlayStates = subOverlays.reduce((acc, o) => {
      const oTabs = Math.max(1, o.tabGroups.reduce((s, t) => s + t.count, 0));
      return acc + oTabs + Math.min(3, o.structuralIfBlocks);
    }, 0);
    const singleLayerStates =
      primaryTabCount + Math.min(6, Math.ceil(subStructIfs / 4)) + overlayStates + subMenus;
    const compositionalStates =
      primaryTabCount * (1 + Math.min(5, subOverlays.length + Math.ceil(subMenus / 2))) +
      overlayStates * 2;

    sumSingleLayerStates += singleLayerStates;
    sumOverlayAnchoredStates += compositionalStates;

    perView.push({
      view: path.basename(v.rel, '.svelte'),
      components: sub.length,
      overlays: subOverlays.length,
      panes: subPanes.length,
      tabGroups: subTabs.length,
      tabValues: subTabs.reduce((s, t) => s + t.count, 0),
      structuralIfs: subStructIfs,
      overlayTriggers: subMenus,
      controls: subControls,
      estSingleLayer: singleLayerStates,
      estCompositional: compositionalStates,
    });
  }
  perView.sort((a, b) => b.estCompositional - a.estCompositional);

  const root = fileData.get('App.svelte');
  const rootChildren = root ? root.children : [];
  const globalOverlays = overlays.filter(
    (o) =>
      rootChildren.includes(o.rel) ||
      /ProfileDrawer|AssistantDrawer|Lightbox|CommandPalette|LoginDialog|FirstRunDisclaimer|ExternalUrlModal/.test(
        o.rel,
      ),
  );
  let globalOverlayStates = 0;
  for (const go of globalOverlays) {
    const sub = collectSubgraph(go.rel);
    const subTabs = Math.max(
      1,
      sub.reduce((a, x) => a + x.tabGroups.reduce((s, t) => s + t.count, 0), 0),
    );
    const subMenus = sub.reduce((a, x) => a + x.overlayTriggers, 0);
    const subStructIfs = sub.reduce((a, x) => a + x.structuralIfBlocks, 0);
    globalOverlayStates += subTabs + Math.min(8, Math.ceil(subStructIfs / 3)) + subMenus;
  }

  const tier1Components = views.length + overlays.length + panes.length;
  const tier2BaseScreens = sumSingleLayerStates + globalOverlayStates + 3;
  const tier3CompositionalStates = sumOverlayAnchoredStates + views.length * globalOverlayStates;
  const tier4MobileVisualX8 = tier3CompositionalStates * 8;
  const tier4MobileVisualX16 = tier3CompositionalStates * 16;

  // Event rollups
  const byEventType = [...byType.entries()]
    .map(([eventType, info]) => ({
      eventType,
      total: info.template + info.listener,
      template: info.template,
      listener: info.listener,
      files: info.files.size,
    }))
    .sort((a, b) => b.total - a.total);

  const topFiles = [...byFile.entries()]
    .map(([file, info]) => ({
      file,
      total: info.total,
      distinctEventTypes: info.types.size,
      topTypes: [...info.types.entries()]
        .sort((a, b) => b[1] - a[1])
        .slice(0, 5)
        .map(([k, v]) => `${k}:${v}`)
        .join(', '),
    }))
    .sort((a, b) => b.total - a.total)
    .slice(0, 15);

  const durationMs = Math.round(performance.now() - started);

  return {
    generatedAt: new Date().toISOString(),
    durationMs,
    screens: {
      filesParsed: fileData.size,
      parseErrors,
      tier1Components,
      tier2BaseScreens,
      tier3CompositionalStates,
      tier4MobileVisualX8,
      tier4MobileVisualX16,
      globalOverlayStates,
      totalIfBlocks,
      totalStructuralIfs,
      totalStructuralBranches,
      totalTabModes,
      totalOverlayTriggers,
      totalStaticControls,
      perView,
    },
    events: {
      totalDomEventBindings: handlers.length,
      distinctDomEventTypes: byEventType.length,
      customComponentCallbackProps,
      byEventType,
      topFiles,
      handlers,
    },
  };
}

/**
 * Clean, zero-side-effect JS init script for Playwright `page.addInitScript(...)`.
 * Tracks app `addEventListener` registrations, live event dispatches (including
 * Svelte 5 delegated & inline `on*` handlers via passive capture listeners),
 * unique triggered target signatures, and uncaught listener exceptions.
 */
export const RUNTIME_EVENT_TRACER_INIT_SCRIPT = `(() => {
  if (typeof window === 'undefined' || window.__tpEventTrace) return;

  const CAPTURE_EVENTS = ${JSON.stringify(TRACED_CAPTURE_EVENTS)};
  const firedByType = Object.create(null);
  const listenerRegistrationsByType = Object.create(null);
  const uniqueTargetsByType = Object.create(null);
  const errors = [];
  const MAX_ERRORS = 100;
  const MAX_UNIQUE_PER_TYPE = 500;
  const seenEvents = new WeakSet();
  const listenerWrappers = new WeakMap();
  let isInternalRegistration = false;

  function describeTarget(target) {
    if (!target) return 'unknown';
    if (target === window) return 'window';
    if (target === document) return 'document';
    if (typeof target.tagName === 'string') {
      const tag = target.tagName.toLowerCase();
      const testId = typeof target.getAttribute === 'function' ? target.getAttribute('data-testid') : null;
      if (testId) return tag + '[data-testid=' + testId + ']';
      const aria = typeof target.getAttribute === 'function' ? target.getAttribute('aria-label') : null;
      if (aria) return tag + '[aria=' + aria.slice(0, 40) + ']';
      const id = target.id ? '#' + target.id : '';
      return tag + id;
    }
    return target.constructor && target.constructor.name ? target.constructor.name : 'target';
  }

  function recordFire(eventType, target, ev) {
    const key = String(eventType || '').toLowerCase();
    if (!key) return;
    if (ev && typeof ev === 'object') {
      if (seenEvents.has(ev)) return;
      seenEvents.add(ev);
    }
    firedByType[key] = (firedByType[key] || 0) + 1;
    let set = uniqueTargetsByType[key];
    if (!set) {
      set = new Set();
      uniqueTargetsByType[key] = set;
    }
    if (set.size < MAX_UNIQUE_PER_TYPE) {
      set.add(describeTarget(target));
    }
  }

  function recordError(eventType, target, err) {
    if (errors.length >= MAX_ERRORS) return;
    errors.push({
      eventType: String(eventType || ''),
      target: describeTarget(target),
      message: err && err.message ? String(err.message) : String(err),
    });
  }

  const origAdd = EventTarget.prototype.addEventListener;
  const origRemove = EventTarget.prototype.removeEventListener;

  function getOrCreateWrapper(typeKey, listener) {
    let byType = listenerWrappers.get(listener);
    if (!byType) {
      byType = new Map();
      listenerWrappers.set(listener, byType);
    }
    let wrapped = byType.get(typeKey);
    if (!wrapped) {
      wrapped = function (event) {
        recordFire(typeKey, event && event.target ? event.target : this, event);
        try {
          if (typeof listener === 'function') {
            return listener.call(this, event);
          }
          if (listener && typeof listener.handleEvent === 'function') {
            return listener.handleEvent(event);
          }
        } catch (err) {
          recordError(typeKey, event && event.target ? event.target : this, err);
          throw err;
        }
      };
      byType.set(typeKey, wrapped);
    }
    return wrapped;
  }

  EventTarget.prototype.addEventListener = function (type, listener, options) {
    if (!isInternalRegistration && listener && (typeof listener === 'function' || typeof listener.handleEvent === 'function')) {
      const typeKey = String(type || '').toLowerCase();
      listenerRegistrationsByType[typeKey] = (listenerRegistrationsByType[typeKey] || 0) + 1;
      const wrapped = getOrCreateWrapper(typeKey, listener);
      return origAdd.call(this, type, wrapped, options);
    }
    return origAdd.call(this, type, listener, options);
  };

  EventTarget.prototype.removeEventListener = function (type, listener, options) {
    if (listener && (typeof listener === 'function' || typeof listener.handleEvent === 'function')) {
      const typeKey = String(type || '').toLowerCase();
      const byType = listenerWrappers.get(listener);
      const wrapped = byType && byType.get(typeKey);
      if (wrapped) {
        return origRemove.call(this, type, wrapped, options);
      }
    }
    return origRemove.call(this, type, listener, options);
  };

  // Attach passive capture-phase listeners for Svelte 5 delegated & inline on* handlers
  isInternalRegistration = true;
  try {
    const captureOpts = { capture: true, passive: true };
    for (const evType of CAPTURE_EVENTS) {
      const handler = (ev) => recordFire(evType, ev && ev.target ? ev.target : window, ev);
      origAdd.call(window, evType, handler, captureOpts);
      if (typeof document !== 'undefined' && evType !== 'resize' && evType !== 'popstate' && evType !== 'pageshow' && evType !== 'online' && evType !== 'offline') {
        origAdd.call(document, evType, handler, captureOpts);
      }
    }
  } finally {
    isInternalRegistration = false;
  }

  window.__tpEventTrace = {
    snapshot() {
      const firedOut = {};
      let totalFiredEvents = 0;
      for (const k of Object.keys(firedByType)) {
        firedOut[k] = firedByType[k];
        totalFiredEvents += firedByType[k];
      }
      const regOut = {};
      for (const k of Object.keys(listenerRegistrationsByType)) {
        regOut[k] = listenerRegistrationsByType[k];
      }
      const targetsOut = {};
      for (const k of Object.keys(uniqueTargetsByType)) {
        targetsOut[k] = uniqueTargetsByType[k].size;
      }
      return {
        firedByType: firedOut,
        listenerRegistrationsByType: regOut,
        uniqueTargetsByType: targetsOut,
        totalFiredEvents,
        errors: errors.slice(),
      };
    },
  };
})();`;

/**
 * Compare AST event inventory against a runtime snapshot captured from `window.__tpEventTrace.snapshot()`.
 */
export function summarizeRuntimeEventCoverage(astEvents, runtimeSnapshot) {
  const firedByType = runtimeSnapshot?.firedByType ?? {};
  const regByType = runtimeSnapshot?.listenerRegistrationsByType ?? {};
  const targetsByType = runtimeSnapshot?.uniqueTargetsByType ?? {};
  const handlerErrors = Array.isArray(runtimeSnapshot?.errors) ? runtimeSnapshot.errors : [];

  const handlersByType = new Map();
  for (const h of astEvents.handlers || []) {
    const key = h.eventType.toLowerCase();
    if (!handlersByType.has(key)) handlersByType.set(key, []);
    handlersByType.get(key).push(`${h.file}:${h.line}`);
  }

  const coveredEventTypes = [];
  const blindSpotEventTypes = [];
  let firedEventTypesCount = 0;
  let registeredEventTypesCount = 0;

  for (const row of astEvents.byEventType || []) {
    const key = row.eventType.toLowerCase();
    const runtimeFires = Number(firedByType[key] || 0);
    const runtimeRegistrations = Number(regByType[key] || 0);
    const uniqueTargets = Number(targetsByType[key] || 0);

    let status = 'BLIND_SPOT';
    if (runtimeFires > 0) {
      status = 'COVERED';
      firedEventTypesCount++;
      registeredEventTypesCount++;
    } else if (runtimeRegistrations > 0) {
      status = 'REGISTERED_ONLY';
      registeredEventTypesCount++;
    }

    const entry = {
      eventType: row.eventType,
      astBindings: row.total,
      runtimeFires,
      uniqueTargets,
      status,
    };
    coveredEventTypes.push(entry);

    if (runtimeFires === 0 && row.total > 0) {
      blindSpotEventTypes.push({
        eventType: row.eventType,
        astBindings: row.total,
        status,
        locations: (handlersByType.get(key) || []).slice(0, 5),
      });
    }
  }

  const distinct = astEvents.distinctDomEventTypes || coveredEventTypes.length;
  const typeCoveragePct = distinct > 0 ? Number(((firedEventTypesCount / distinct) * 100).toFixed(1)) : 0;

  return {
    firedEventTypesCount,
    registeredEventTypesCount,
    distinctAstEventTypes: distinct,
    typeCoveragePct,
    coveredEventTypes,
    blindSpotEventTypes,
    handlerErrors,
  };
}

/**
 * Render crisp Markdown tables for embedding into coverage reports and real-smoke outputs.
 */
export function renderAstAndEventCoverageMarkdown(astInventory, runtimeEventSummary, liveStatesCount) {
  const s = astInventory.screens;
  const e = astInventory.events;
  const lines = [];

  lines.push('### AST Screen & State Inventory');
  lines.push('');
  lines.push('| Metric | Count |');
  lines.push('| --- | ---: |');
  lines.push(`| Svelte files parsed (errors) | ${s.filesParsed} (${s.parseErrors}) |`);
  lines.push(`| Tier 1: Screen-level components (views/overlays/panes) | ${s.tier1Components} |`);
  lines.push(`| Tier 2: Distinct base screens & overlays | ${s.tier2BaseScreens} |`);
  lines.push(`| Tier 3: Reachable compositional states | ${s.tier3CompositionalStates} |`);
  lines.push(`| Tier 4: Mobile visual matrix (2 themes × 4 viewports) | ${s.tier4MobileVisualX8} |`);
  lines.push(`| Tier 4: Mobile visual matrix (incl. font scale ×16) | ${s.tier4MobileVisualX16} |`);
  if (typeof liveStatesCount === 'number') {
    const basePct = s.tier2BaseScreens > 0 ? ((liveStatesCount / s.tier2BaseScreens) * 100).toFixed(1) : '0.0';
    lines.push(`| Live tested states in this run | ${liveStatesCount} (${basePct}% of Tier 2) |`);
  }
  lines.push(`| Structural \`#if\` blocks / branches | ${s.totalStructuralIfs} / ${s.totalStructuralBranches} |`);
  lines.push(`| Detected tab/mode values | ${s.totalTabModes} |`);
  lines.push(`| Overlay triggers / static interactive controls | ${s.totalOverlayTriggers} / ${s.totalStaticControls} |`);
  lines.push(`| AST scan duration | ${astInventory.durationMs} ms |`);
  lines.push('');

  lines.push('### DOM Event Coverage');
  lines.push('');
  lines.push(
    `AST found **${e.totalDomEventBindings}** DOM event bindings across **${e.distinctDomEventTypes}** distinct event types ` +
      `(plus **${e.customComponentCallbackProps}** custom component \`on*\` callback props).`,
  );

  if (runtimeEventSummary) {
    lines.push('');
    lines.push(
      `Runtime tracer fired **${runtimeEventSummary.firedEventTypesCount}/${runtimeEventSummary.distinctAstEventTypes}** ` +
        `(${runtimeEventSummary.typeCoveragePct}%) AST event types; **${runtimeEventSummary.registeredEventTypesCount}** types had runtime listener registrations; ` +
        `**${runtimeEventSummary.handlerErrors.length}** listener errors.`,
    );
    lines.push('');
    lines.push('| Event Type | AST Bindings | Runtime Fires | Unique Targets | Status |');
    lines.push('| --- | ---: | ---: | ---: | --- |');
    for (const row of runtimeEventSummary.coveredEventTypes) {
      lines.push(`| \`${row.eventType}\` | ${row.astBindings} | ${row.runtimeFires} | ${row.uniqueTargets} | ${row.status} |`);
    }

    if (runtimeEventSummary.blindSpotEventTypes.length > 0) {
      lines.push('');
      lines.push('#### Blind-Spot Event Types (0 Runtime Fires)');
      lines.push('');
      lines.push('| Event Type | AST Bindings | Status | Top AST Locations |');
      lines.push('| --- | ---: | --- | --- |');
      for (const b of runtimeEventSummary.blindSpotEventTypes) {
        const locs = b.locations.map((l) => `\`${l}\``).join(', ');
        lines.push(`| \`${b.eventType}\` | ${b.astBindings} | ${b.status} | ${locs} |`);
      }
    }

    if (runtimeEventSummary.handlerErrors.length > 0) {
      lines.push('');
      lines.push('#### Runtime Listener Errors');
      lines.push('');
      for (const err of runtimeEventSummary.handlerErrors) {
        lines.push(`- \`${err.eventType}\` on \`${err.target}\`: ${err.message}`);
      }
    }
  } else {
    lines.push('');
    lines.push('| Event Type | Total | Template | Listener | Files |');
    lines.push('| --- | ---: | ---: | ---: | ---: |');
    for (const row of e.byEventType) {
      lines.push(`| \`${row.eventType}\` | ${row.total} | ${row.template} | ${row.listener} | ${row.files} |`);
    }
  }

  return lines.join('\n') + '\n';
}

function findRepoRoot() {
  let dir = path.dirname(fileURLToPath(import.meta.url));
  for (let i = 0; i < 6; i++) {
    if (fs.existsSync(path.join(dir, 'apps/web/package.json'))) return dir;
    const parent = path.dirname(dir);
    if (parent === dir) break;
    dir = parent;
  }
  return process.cwd();
}

function runCli() {
  const args = process.argv.slice(2);
  if (args.includes('--help') || args.includes('-h')) {
    console.log(`Usage: node tests/e2e/helpers/ui-ast-inventory.mjs [options]

Options:
  --summary         Print concise human-readable summary (default)
  --json            Print full JSON inventory
  --markdown        Print Markdown tables
  --repo <path>     Repository root (auto-detected)
  -h, --help        Show this help`);
    return;
  }

  let repoRoot = findRepoRoot();
  const repoIdx = args.indexOf('--repo');
  if (repoIdx !== -1 && args[repoIdx + 1]) {
    repoRoot = path.resolve(args[repoIdx + 1]);
  }

  const inventory = analyzeUiAstInventory(repoRoot);

  if (args.includes('--json')) {
    console.log(JSON.stringify(inventory, null, 2));
    return;
  }

  if (args.includes('--markdown')) {
    process.stdout.write(renderAstAndEventCoverageMarkdown(inventory, null));
    return;
  }

  const s = inventory.screens;
  const e = inventory.events;
  console.log(`UI AST Inventory (${inventory.durationMs} ms) — ${s.filesParsed} .svelte files, ${s.parseErrors} parse errors`);
  console.log(`  Tier 1 (screen-level components): ${s.tier1Components}`);
  console.log(`  Tier 2 (base screens & overlays): ${s.tier2BaseScreens}`);
  console.log(`  Tier 3 (compositional states):    ${s.tier3CompositionalStates}`);
  console.log(`  Tier 4 (mobile visual ×8 / ×16):  ${s.tier4MobileVisualX8} / ${s.tier4MobileVisualX16}`);
  console.log(`  Global overlay states:            ${s.globalOverlayStates}`);
  console.log(`  #if / structural / branches:      ${s.totalIfBlocks} / ${s.totalStructuralIfs} / ${s.totalStructuralBranches}`);
  console.log(`  Tab modes / overlays / controls:  ${s.totalTabModes} / ${s.totalOverlayTriggers} / ${s.totalStaticControls}`);
  console.log(`  DOM events:                       ${e.totalDomEventBindings} bindings across ${e.distinctDomEventTypes} distinct types (+${e.customComponentCallbackProps} component on* callbacks)`);
  console.log(`  Top event types:                  ${e.byEventType.slice(0, 8).map((r) => `${r.eventType}:${r.total}`).join(', ')}`);
}

const isMain = process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (isMain) {
  runCli();
}
