#!/usr/bin/env node
/**
 * Tieba Prime — Real-Account Mobile Touch + Half-Screen IME Read-Only Acceptance Suite
 *
 * Strictly local, read-only UX acceptance distilled from the Round 2 (W8) mobile QA pass.
 * Explicitly NOT intended for public GitHub CI.
 *
 * Safety rails (non-negotiable):
 *  1. Never mutates the source data directory — copies it into an ephemeral 0700 mkdtempSync
 *     folder under os.tmpdir() and deletes it on exit (unless --keep-tmp is supplied).
 *  2. Never reads, logs, or prints master.key, BDUSS, STOKEN, or Cookie values.
 *  3. Always launches tieba-prime with TIEBA_PRIME_TEST_GUARD=1 (and strips write allowlists);
 *     refuses to run if the caller disabled TIEBA_PRIME_TEST_GUARD; verifies
 *     /api/health reports test_guard_active === true before opening the browser.
 *  4. Registers a deny-by-default Playwright route interceptor that aborts any mutating
 *     (POST/PUT/PATCH/DELETE) request to /api/* (except strictly ephemeral bootstrap
 *     POST /api/auth/ws-ticket and POST /api/accounts/qr/start) and external Baidu origins.
 *  5. Cleans up browser, static server, spawned tieba-prime process, and temp data dir on
 *     SIGINT, SIGTERM, and normal/error exit.
 */

import { spawn } from 'node:child_process';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import { createRequire } from 'node:module';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  RUNTIME_EVENT_TRACER_INIT_SCRIPT,
  analyzeUiAstInventory,
  renderAstAndEventCoverageMarkdown,
  summarizeRuntimeEventCoverage,
} from '../e2e/helpers/ui-ast-inventory.mjs';
import {
  ALL_SCENARIOS,
  DEFAULT_ALLOWED_MUTATING_API_RE,
  DEFAULT_BAIDU_HOST_RE,
  attachPageGuardAndListeners,
  buildAstDenominatorReport,
  createScenarioTracker,
  parseScenariosFlag,
  runPureSelfChecks,
} from './scenarios/helpers.mjs';
import { runUnfollowedForumMatrix } from './scenarios/unfollowed-forum.mjs';
import { runColdRestartCache } from './scenarios/cold-restart-cache.mjs';
import { runMediaGesturesAndLongImage } from './scenarios/media-gestures.mjs';
import { runDeeplinkSmartPasteMatrix } from './scenarios/deeplink-smart-paste.mjs';
import { runSignBarAndDossier } from './scenarios/sign-bar-dossier.mjs';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const REPO_ROOT = path.resolve(__dirname, '../..');
const require = createRequire(import.meta.url);

const ALL_SUITES = ['home', 'thread', 'search', 'profile', 'modhub', 'assistant', 'messages', 'settings'];

// Mutating /api/* allowlist: strictly read-only/ephemeral session bootstrap only.
// Everything else (POST/PUT/PATCH/DELETE) is aborted by Playwright before leaving the browser.
const ALLOWED_MUTATING_API_RE = DEFAULT_ALLOWED_MUTATING_API_RE;
const BAIDU_HOST_RE = DEFAULT_BAIDU_HOST_RE;

const MIME = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.mjs': 'text/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.svg': 'image/svg+xml',
  '.png': 'image/png',
  '.jpg': 'image/jpeg',
  '.jpeg': 'image/jpeg',
  '.webp': 'image/webp',
  '.ico': 'image/x-icon',
  '.woff': 'font/woff',
  '.woff2': 'font/woff2',
  '.json': 'application/json',
};

const HELP_TEXT = `\
Usage: node tests/real-smoke/mobile-touch-ime.mjs [options]

Local, strictly read-only mobile real-touch + half-screen IME acceptance script.
Copies your data directory to an isolated temp folder, forces TIEBA_PRIME_TEST_GUARD=1,
and aborts all mutating API requests at the Playwright network layer.

Options:
  --bin <path>                 tieba-prime server binary (env: TIEBA_PRIME_SERVER_BIN)
                               Auto-detects: target/release/tieba-prime,
                               target/debug/tieba-prime, /tmp/tp-cargo-w6/debug/tieba-prime
  --web-dist <path>            Built frontend dist directory (default: apps/web/dist)
  --data-dir <path>            Source data directory containing tieba-prime.db & master.key
                               (env: TIEBA_PRIME_DATA_DIR)
                               Auto-detects: ~/.local/share/tieba-prime, ~/.tieba-prime
  --out-dir <path>             Directory for report.json and screenshots
                               (default: ephemeral dir under os.tmpdir())
  --playwright-module <path>   Playwright module path (env: TIEBA_PRIME_PLAYWRIGHT_MODULE)
                               Auto-resolves: tests/e2e/node_modules/playwright, playwright
  --port-api <port>            Local API server port (default: auto-selected free port)
  --port-web <port>            Local static dist server port (default: auto-selected free port)
  --only <ids>                 Comma-separated suite IDs to run:
                               ${ALL_SUITES.join(', ')}
  --scenarios <csv>            Deep usage scenarios (default: all). Valid: all, none,
                               ${ALL_SCENARIOS.join(', ')}
  --self-check                 Run pure non-network helper & AST report checks and exit
  --shots <mode>               Screenshot mode: key | fail | all (default: key)
  --keep-tmp                   Keep temporary copied data directory after exit
  --check-touch-targets        Fail checks when visible interactive targets are < 28px
  -h, --help                   Show this help message and exit

Exit codes:
  0  All executed checks passed (no unexpected errors)
  1  One or more checks failed or unexpected runtime/API errors occurred
  2  Invalid CLI arguments, missing prerequisites, or safety guard violation
`;

function failUsage(msg) {
  console.error(`ERROR: ${msg}\n`);
  console.error(HELP_TEXT);
  process.exit(2);
}

function parseArgs(argv) {
  const opts = {
    bin: process.env.TIEBA_PRIME_SERVER_BIN || '',
    webDist: path.join(REPO_ROOT, 'apps/web/dist'),
    dataDir: process.env.TIEBA_PRIME_DATA_DIR || '',
    outDir: '',
    playwrightModule: process.env.TIEBA_PRIME_PLAYWRIGHT_MODULE || '',
    portApi: 0,
    portWeb: 0,
    only: null,
    scenarios: [...ALL_SCENARIOS],
    shots: 'key',
    theme: 'light',
    keepTmp: false,
    checkTouchTargets: false,
    selfCheck: false,
    help: false,
  };

  const needValue = (i, flag) => {
    if (i + 1 >= argv.length || argv[i + 1].startsWith('--')) {
      failUsage(`Option ${flag} requires a value`);
    }
    return argv[i + 1];
  };

  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === '-h' || arg === '--help') {
      opts.help = true;
    } else if (arg === '--bin') {
      opts.bin = needValue(i++, arg);
    } else if (arg === '--web-dist') {
      opts.webDist = needValue(i++, arg);
    } else if (arg === '--data-dir') {
      opts.dataDir = needValue(i++, arg);
    } else if (arg === '--out-dir') {
      opts.outDir = needValue(i++, arg);
    } else if (arg === '--playwright-module') {
      opts.playwrightModule = needValue(i++, arg);
    } else if (arg === '--port-api') {
      opts.portApi = parsePort(needValue(i++, arg), '--port-api');
    } else if (arg === '--port-web') {
      opts.portWeb = parsePort(needValue(i++, arg), '--port-web');
    } else if (arg === '--only') {
      const ids = needValue(i++, arg)
        .split(',')
        .map((s) => s.trim().toLowerCase())
        .filter(Boolean);
      if (ids.length === 0) failUsage('--only requires at least one suite ID');
      const invalid = ids.filter((id) => !ALL_SUITES.includes(id));
      if (invalid.length > 0) {
        failUsage(`Unknown suite ID(s) in --only: ${invalid.join(', ')}. Valid: ${ALL_SUITES.join(', ')}`);
      }
      opts.only = new Set(ids);
    } else if (arg === '--scenarios') {
      const raw = needValue(i++, arg);
      try {
        opts.scenarios = parseScenariosFlag(raw);
      } catch (err) {
        failUsage(String(err.message || err));
      }
    } else if (arg === '--self-check') {
      opts.selfCheck = true;
    } else if (arg === '--shots') {
      const mode = needValue(i++, arg).toLowerCase();
      if (!['key', 'fail', 'all'].includes(mode)) {
        failUsage(`Invalid --shots value "${mode}". Expected: key, fail, or all`);
      }
      opts.shots = mode;
    } else if (arg === '--theme') {
      const theme = needValue(i++, arg).toLowerCase();
      if (!['light', 'dark'].includes(theme)) {
        failUsage(`Invalid --theme value "${theme}". Expected: light or dark`);
      }
      opts.theme = theme;
    } else if (arg === '--keep-tmp') {
      opts.keepTmp = true;
    } else if (arg === '--check-touch-targets') {
      opts.checkTouchTargets = true;
    } else {
      failUsage(`Unknown argument: ${arg}`);
    }
  }
  return opts;
}

function parsePort(raw, flag) {
  const n = Number(raw);
  if (!Number.isInteger(n) || n < 1 || n > 65535) {
    failUsage(`Invalid ${flag} "${raw}". Expected integer 1..65535`);
  }
  return n;
}

function resolveBinary(explicit) {
  if (explicit) {
    const abs = path.resolve(explicit);
    if (!fs.existsSync(abs) || !fs.statSync(abs).isFile()) {
      failUsage(`Server binary not found: ${abs}`);
    }
    return abs;
  }
  const exe = process.platform === 'win32' ? '.exe' : '';
  const candidates = [
    path.join(REPO_ROOT, `target/release/tieba-prime${exe}`),
    path.join(REPO_ROOT, `target/debug/tieba-prime${exe}`),
    `/tmp/tp-cargo-w6/debug/tieba-prime${exe}`,
  ];
  for (const c of candidates) {
    if (fs.existsSync(c) && fs.statSync(c).isFile()) return c;
  }
  failUsage(
    `Could not auto-detect tieba-prime binary. Checked:\n  - ${candidates.join('\n  - ')}\nPass --bin <path> or set TIEBA_PRIME_SERVER_BIN.`,
  );
}

function resolveDataDir(explicit) {
  if (explicit) {
    const abs = path.resolve(explicit);
    if (!fs.existsSync(abs) || !fs.statSync(abs).isDirectory()) {
      failUsage(`Data directory not found: ${abs}`);
    }
    return abs;
  }
  const home = os.homedir();
  const candidates = [
    path.join(home, '.local', 'share', 'tieba-prime'),
    path.join(home, '.tieba-prime'),
  ];
  for (const c of candidates) {
    if (fs.existsSync(c) && fs.statSync(c).isDirectory()) return c;
  }
  failUsage(
    `Could not auto-detect data directory. Checked:\n  - ${candidates.join('\n  - ')}\nPass --data-dir <path> or set TIEBA_PRIME_DATA_DIR.`,
  );
}

function resolveWebDist(explicit) {
  const abs = path.resolve(explicit);
  const indexHtml = path.join(abs, 'index.html');
  if (!fs.existsSync(indexHtml)) {
    failUsage(`Web dist index.html not found at ${indexHtml}. Build apps/web or pass --web-dist <path>.`);
  }
  return abs;
}

function loadPlaywright(explicit) {
  const candidates = explicit
    ? [explicit]
    : [
        path.join(REPO_ROOT, 'tests/e2e/node_modules/playwright'),
        'playwright',
        path.join(REPO_ROOT, 'tests/e2e/node_modules/@playwright/test'),
        '@playwright/test',
      ];
  const errs = [];
  for (const c of candidates) {
    try {
      const mod = require(c);
      if (mod?.chromium) return { chromium: mod.chromium, source: c };
    } catch (e) {
      errs.push(`${c}: ${e.code || e.message}`);
    }
  }
  failUsage(`Could not resolve Playwright module. Tried:\n  - ${errs.join('\n  - ')}\nPass --playwright-module <path>.`);
}

function findChromiumExecutable(chromium) {
  try {
    const p = chromium.executablePath();
    if (p && fs.existsSync(p)) return p;
  } catch {
    // Fall through to cache scan.
  }
  const cacheRoot = path.join(os.homedir(), '.cache', 'ms-playwright');
  if (!fs.existsSync(cacheRoot)) return undefined;
  const entries = fs.readdirSync(cacheRoot).sort().reverse();
  for (const name of entries) {
    if (name.startsWith('chromium_headless_shell-')) {
      const bin = path.join(cacheRoot, name, 'chrome-linux', 'headless_shell');
      if (fs.existsSync(bin)) return bin;
    }
  }
  for (const name of entries) {
    if (name.startsWith('chromium-')) {
      const bin = path.join(cacheRoot, name, 'chrome-linux', 'chrome');
      if (fs.existsSync(bin)) return bin;
    }
  }
  return undefined;
}

function copyDataDirIsolated(srcDir) {
  const hasDb = fs.readdirSync(srcDir).some((name) => name.endsWith('.db'));
  if (!hasDb) {
    failUsage(`Source data directory does not contain any *.db file: ${srcDir}`);
  }
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'tieba-prime-real-smoke-'));
  fs.chmodSync(tmpDir, 0o700);
  // Opaque binary copy — never reads or logs master.key / DB contents.
  // Skip lock files so the isolated server never collides with a running instance lock.
  fs.cpSync(srcDir, tmpDir, {
    recursive: true,
    preserveTimestamps: false,
    filter: (src) => {
      const base = path.basename(src);
      if (base.endsWith('.lock')) return false;
      try {
        const st = fs.lstatSync(src);
        return st.isDirectory() || st.isFile();
      } catch {
        return false;
      }
    },
  });
  return tmpDir;
}

async function getFreePort() {
  return new Promise((resolve, reject) => {
    const srv = net.createServer();
    srv.unref();
    srv.on('error', reject);
    srv.listen(0, '127.0.0.1', () => {
      const addr = srv.address();
      srv.close(() => resolve(addr.port));
    });
  });
}

async function waitForHealth(apiBase, localToken, timeoutMs = 15000) {
  const start = Date.now();
  let lastErr = null;
  while (Date.now() - start < timeoutMs) {
    try {
      const res = await fetch(`${apiBase}/api/health`, {
        headers: { Authorization: `Bearer ${localToken}` },
      });
      if (res.ok) {
        const json = await res.json();
        if (json?.data?.test_guard_active !== true) {
          throw new Error('SAFETY ABORT: /api/health did not report data.test_guard_active === true');
        }
        return json.data;
      }
      lastErr = new Error(`/api/health returned HTTP ${res.status}`);
    } catch (e) {
      if (String(e.message || e).includes('SAFETY ABORT')) throw e;
      lastErr = e;
    }
    await new Promise((r) => setTimeout(r, 250));
  }
  throw new Error(`API server health timeout after ${timeoutMs}ms (${lastErr?.message || 'no response'})`);
}

function redactUrl(rawUrl) {
  try {
    const u = new URL(rawUrl);
    return `${u.origin}${u.pathname}`;
  } catch {
    return String(rawUrl).split('?')[0];
  }
}

function startStaticServer(distDir, port) {
  const server = http.createServer((req, res) => {
    const reqUrl = new URL(req.url || '/', `http://127.0.0.1:${port}`);
    let safeRel = path.normalize(decodeURIComponent(reqUrl.pathname)).replace(/^(\.\.[/\\])+/, '');
    if (safeRel === '/' || safeRel === '\\' || safeRel === '') safeRel = 'index.html';
    let fp = path.join(distDir, safeRel);
    if (!fp.startsWith(distDir) || !fs.existsSync(fp) || fs.statSync(fp).isDirectory()) {
      fp = path.join(distDir, 'index.html');
    }
    res.writeHead(200, { 'Content-Type': MIME[path.extname(fp).toLowerCase()] || 'application/octet-stream' });
    fs.createReadStream(fp).pipe(res);
  });
  return new Promise((resolve, reject) => {
    server.once('error', reject);
    server.listen(port, '127.0.0.1', () => resolve(server));
  });
}

async function stopProcess(proc) {
  if (!proc || proc.exitCode !== null || proc.killed) return;
  await new Promise((resolve) => {
    const timer = setTimeout(() => {
      try {
        proc.kill('SIGKILL');
      } catch {
        // Already gone.
      }
      resolve();
    }, 4000);
    timer.unref?.();
    proc.once('exit', () => {
      clearTimeout(timer);
      resolve();
    });
    try {
      proc.kill('SIGTERM');
    } catch {
      clearTimeout(timer);
      resolve();
    }
  });
}

function formatTable(checks) {
  const rows = checks.map((c) => {
    const detail = c.reasons.length ? c.reasons.join('; ') : c.summary || 'ok';
    return [c.status, c.suite, c.id, `${c.viewport}`, detail.slice(0, 120)];
  });
  const headers = ['STATUS', 'SUITE', 'CHECK', 'VIEWPORT', 'DETAIL'];
  const widths = headers.map((h, i) => Math.max(h.length, ...rows.map((r) => r[i].length)));
  const fmt = (cols) => cols.map((v, i) => v.padEnd(widths[i])).join('  ');
  return [fmt(headers), fmt(widths.map((w) => '-'.repeat(w))), ...rows.map(fmt)].join('\n');
}

async function main() {
  const opts = parseArgs(process.argv.slice(2));
  if (opts.help) {
    console.log(HELP_TEXT);
    return;
  }
  if (opts.selfCheck) {
    const results = runPureSelfChecks();
    for (const line of results) console.log(line);
    console.log(`Self-check passed (${results.length} assertions, 0 network calls).`);
    return;
  }

  // Safety rail: refuse to run if caller explicitly turned off TIEBA_PRIME_TEST_GUARD.
  const callerGuard = process.env.TIEBA_PRIME_TEST_GUARD;
  if (callerGuard !== undefined && callerGuard !== '' && callerGuard !== '1') {
    failUsage(
      `Refusing to run with TIEBA_PRIME_TEST_GUARD=${callerGuard}. This read-only script requires TIEBA_PRIME_TEST_GUARD=1.`,
    );
  }
  process.env.TIEBA_PRIME_TEST_GUARD = '1';

  const binPath = resolveBinary(opts.bin);
  const srcDataDir = resolveDataDir(opts.dataDir);
  const webDistDir = resolveWebDist(opts.webDist);
  const { chromium, source: playwrightSource } = loadPlaywright(opts.playwrightModule);
  const chromiumExec = findChromiumExecutable(chromium);

  const outDir = opts.outDir
    ? path.resolve(opts.outDir)
    : fs.mkdtempSync(path.join(os.tmpdir(), 'tieba-prime-real-smoke-out-'));
  fs.mkdirSync(outDir, { recursive: true });
  const shotDir = path.join(outDir, 'screenshots');
  fs.mkdirSync(shotDir, { recursive: true });

  const apiPort = opts.portApi || (await getFreePort());
  let webPort = opts.portWeb || (await getFreePort());
  if (webPort === apiPort) webPort = await getFreePort();
  const apiBase = `http://127.0.0.1:${apiPort}`;
  const wsUrl = `ws://127.0.0.1:${apiPort}`;
  const appOrigin = `http://127.0.0.1:${webPort}`;
  const localToken = `real-smoke-${crypto.randomBytes(12).toString('hex')}`;

  const tmpDataDir = copyDataDirIsolated(srcDataDir);
  const apiLogPath = path.join(outDir, 'server.log');
  const apiLogFd = fs.openSync(apiLogPath, 'w');

  let apiProc = null;
  let staticServer = null;
  let browser = null;
  let cleaned = false;

  const checks = [];
  const blockedRequests = [];
  const consoleErrors = [];
  const pageErrors = [];
  const apiErrors = [];
  const visionManifest = [];
  let shotSeq = 0;

  const cleanup = async () => {
    if (cleaned) return;
    cleaned = true;
    await browser?.close().catch(() => {});
    if (staticServer) {
      await new Promise((r) => staticServer.close(() => r()));
    }
    await stopProcess(apiProc);
    try {
      fs.closeSync(apiLogFd);
    } catch {
      // Ignore already closed fd.
    }
    if (!opts.keepTmp) {
      fs.rmSync(tmpDataDir, { recursive: true, force: true });
    }
  };

  const onSignal = (sig) => {
    console.error(`\nReceived ${sig}, cleaning up...`);
    cleanup().finally(() => process.exit(130));
  };
  process.once('SIGINT', onSignal);
  process.once('SIGTERM', onSignal);

  const shouldRun = (suite) => !opts.only || opts.only.has(suite);
  const activeMain = (page) => page.locator('main:not([aria-hidden="true"])').first();
  const wait = (page, ms = 300) => page.waitForTimeout(ms);

  async function takeShot(page, label, meta = {}) {
    shotSeq += 1;
    const safe = label.replace(/[^a-zA-Z0-9_-]/g, '_').slice(0, 64);
    const filename = `${String(shotSeq).padStart(2, '0')}_${safe}.png`;
    await page.screenshot({ path: path.join(shotDir, filename), fullPage: false });
    const domMetrics = await page
      .evaluate(() => ({
        viewport: { width: window.innerWidth, height: window.innerHeight },
        visualViewportHeight: window.visualViewport ? Math.round(window.visualViewport.height) : window.innerHeight,
        scrollWidth: document.documentElement.scrollWidth,
        overflowPx: Math.max(0, document.documentElement.scrollWidth - window.innerWidth),
        activeTag: document.activeElement?.tagName?.toLowerCase() || null,
        openDialogs: document.querySelectorAll('dialog[open], [role="dialog"]').length,
        openDrawers: document.querySelectorAll('aside:not([aria-hidden="true"])').length,
        dark: document.documentElement.classList.contains('dark') || document.documentElement.dataset.theme === 'dark',
      }))
      .catch(() => null);
    const theme = meta.theme || (domMetrics?.dark ? 'dark' : 'light');
    const viewport =
      meta.viewport ||
      (domMetrics ? `${domMetrics.viewport.width}x${domMetrics.viewport.height}` : 'unknown');
    visionManifest.push({
      id: label,
      file: filename,
      route: meta.route || label.split('_')[0] || 'unknown',
      viewport,
      theme,
      state: meta.state || label,
      domMetrics,
    });
    return `screenshots/${filename}`;
  }

  async function setViewport(page, width, height) {
    await page.evaluate(() => window.__resetFakeVV?.());
    await page.setViewportSize({ width, height });
    await page.evaluate(() => {
      window.dispatchEvent(new Event('resize'));
      window.visualViewport?.dispatchEvent(new Event('resize'));
    });
    await wait(page, 260);
  }

  async function setVisualViewportOnly(page, vvHeight, offsetTop = 0) {
    await page.evaluate(
      ([h, top]) => window.__setFakeVV?.(h, top),
      [vvHeight, offsetTop],
    );
    await wait(page, 240);
  }

  async function resetVisualViewportOnly(page) {
    await page.evaluate(() => window.__resetFakeVV?.());
    await wait(page, 180);
  }

  async function focusViaTap(page, loc) {
    try {
      await loc.scrollIntoViewIfNeeded({ timeout: 2000 }).catch(() => {});
      await loc.tap({ timeout: 2000 });
    } catch {
      await loc.evaluate((el) => {
        el.focus?.();
        el.dispatchEvent(new FocusEvent('focusin', { bubbles: true }));
      }).catch(() => {});
    }
    await wait(page, 240);
  }

  async function dismissDialogs(page) {
    for (let i = 0; i < 4; i += 1) {
      const dlg = page.locator('dialog[open]').last();
      if (!(await dlg.isVisible().catch(() => false))) break;
      const btn = dlg.locator('button[aria-label="关闭"], button:has-text("取消")').first();
      if (await btn.isVisible().catch(() => false)) {
        await btn.tap().catch(() => btn.click().catch(() => {}));
      } else {
        await page.keyboard.press('Escape').catch(() => {});
      }
      await wait(page, 220);
    }
  }

  async function closeDrawer(page) {
    for (let i = 0; i < 3; i += 1) {
      const aside = page.locator('aside:visible').last();
      if (!(await aside.count().catch(() => 0))) break;
      const btn = aside.locator('button[aria-label="关闭"]').first();
      if (await btn.isVisible().catch(() => false)) {
        await btn.tap().catch(() => btn.click().catch(() => {}));
      } else {
        await page.keyboard.press('Escape').catch(() => {});
      }
      await wait(page, 240);
    }
  }

  async function goBackMobile(page) {
    const btn = page
      .locator('[data-testid="mobile-back-btn"], button[aria-label="返回上一页"], button[aria-label="返回"]')
      .first();
    if (await btn.isVisible().catch(() => false)) {
      await btn.tap().catch(() => {});
      await wait(page, 420);
      return true;
    }
    return false;
  }

  async function tapRootTab(page, key) {
    await dismissDialogs(page);
    await closeDrawer(page);
    await setViewport(page, 360, 800);
    await page.evaluate(() => document.activeElement?.blur?.()).catch(() => {});
    await wait(page, 100);
    for (let i = 0; i < 6; i += 1) {
      const navBtn = page.locator(`[data-testid="nav-item-${key}"]`).first();
      if (await navBtn.isVisible().catch(() => false)) {
        await navBtn.tap();
        await wait(page, 600);
        return true;
      }
      if (!(await goBackMobile(page))) break;
    }
    return false;
  }

  function recordSkip(suite, id, viewport, reason) {
    checks.push({ id, suite, viewport, vvHeight: null, status: 'SKIP', reasons: [reason], summary: reason, metrics: null, screenshot: null });
    console.log(`[SKIP] ${suite}/${id} (${viewport}) :: ${reason}`);
  }

  async function audit(page, suite, id, options = {}) {
    const {
      expectFocus = false,
      scopeSelector = null,
      ctaSelectors = [],
      keyShot = false,
      checkBottomNavHidden = false,
      minInputWidth = 0,
      checkDuplicateEmoji = false,
      checkNoDesktopShortcutHint = false,
      minFloorReplyHeight = 0,
      minProfileTabHeight = 0,
      extraAssert = null,
      summary = '',
    } = options;

    const metrics = await page.evaluate(
      ({ scopeSelector, ctaSelectors }) => {
        const vw = window.innerWidth;
        const vh = window.innerHeight;
        const vvH = window.visualViewport ? window.visualViewport.height : vh;
        const vvTop = window.visualViewport ? window.visualViewport.offsetTop : 0;
        const effBottom = vvTop + vvH;
        const round = (n) => Math.round(n * 10) / 10;

        // Correctly excludes non-<summary> descendants inside closed <details>,
        // avoiding false-positive layout/overlap findings in Chromium.
        const isInsideClosedDetails = (el) => {
          let cur = el;
          while (cur && cur !== document.documentElement) {
            const det = cur.parentElement?.closest('details:not([open])');
            if (!det) return false;
            const directSummary = [...det.children].find((c) => c.tagName === 'SUMMARY');
            if (directSummary && (cur === directSummary || directSummary.contains(cur))) {
              cur = det;
              continue;
            }
            return true;
          }
          return false;
        };

        const isVisible = (el) => {
          if (!el || !(el instanceof HTMLElement)) return false;
          if (isInsideClosedDetails(el)) return false;
          const st = getComputedStyle(el);
          if (st.display === 'none' || st.visibility === 'hidden' || parseFloat(st.opacity) === 0) return false;
          if (el.closest('[hidden],[aria-hidden="true"]')) return false;
          const r = el.getBoundingClientRect();
          return r.width > 1 && r.height > 1;
        };

        const clippedRect = (el) => {
          const r = el.getBoundingClientRect();
          let l = r.left;
          let ri = r.right;
          let t = r.top;
          let b = r.bottom;
          let q = el.parentElement;
          while (q && q !== document.documentElement) {
            const st = getComputedStyle(q);
            const clipX = /hidden|auto|scroll|clip/.test(st.overflowX);
            const clipY = /hidden|auto|scroll|clip/.test(st.overflowY);
            if (clipX || clipY) {
              const pr = q.getBoundingClientRect();
              if (clipX) {
                l = Math.max(l, pr.left);
                ri = Math.min(ri, pr.right);
              }
              if (clipY) {
                t = Math.max(t, pr.top);
                b = Math.min(b, pr.bottom);
              }
            }
            // Top-layer modal <dialog> escapes overflow clipping of all DOM ancestors above it.
            if (q.tagName === 'DIALOG' && q.matches(':modal')) break;
            q = q.parentElement;
          }
          return {
            left: l,
            right: ri,
            top: t,
            bottom: b,
            width: Math.max(0, ri - l),
            height: Math.max(0, b - t),
            raw: { top: round(r.top), bottom: round(r.bottom), left: round(r.left), right: round(r.right), width: round(r.width), height: round(r.height) },
          };
        };

        const tagOf = (el) =>
          `${el.tagName.toLowerCase()}${el.getAttribute('data-testid') ? `[${el.getAttribute('data-testid')}]` : ''}${
            el.getAttribute('aria-label')
              ? `(aria="${el.getAttribute('aria-label').slice(0, 20)}")`
              : el.getAttribute('placeholder')
                ? `(ph="${el.getAttribute('placeholder').slice(0, 16)}")`
                : ''
          }`;

        const dlg = [...document.querySelectorAll('dialog[open]')].at(-1) || null;
        const drw = [...document.querySelectorAll('aside')].filter((a) => isVisible(a)).at(-1) || null;
        const scope =
          (scopeSelector === 'drawer' ? drw : scopeSelector ? document.querySelector(scopeSelector) : null) ||
          dlg ||
          drw ||
          document.querySelector('main:not([aria-hidden="true"])') ||
          document.body;

        const ae = document.activeElement;
        const focusInfo =
          ae && ae instanceof HTMLElement && ae !== document.body && !isInsideClosedDetails(ae)
            ? (() => {
                const cr = clippedRect(ae);
                const r = cr.raw;
                const inEffVp = cr.height > 4 && r.top >= vvTop - 1 && r.bottom <= effBottom + 1;
                const hit = inEffVp
                  ? document.elementFromPoint(
                      Math.min(Math.max(cr.left + cr.width / 2, 1), vw - 1),
                      Math.min(Math.max(cr.top + cr.height / 2, 1), Math.min(vh, effBottom) - 1),
                    )
                  : null;
                const occluded = Boolean(hit && hit !== ae && !ae.contains(hit) && !hit.contains(ae));
                return {
                  el: tagOf(ae),
                  isEditable: /INPUT|TEXTAREA|SELECT/.test(ae.tagName) || ae.isContentEditable,
                  rect: r,
                  clippedHeight: round(cr.height),
                  inEffVp,
                  occluded,
                  occluder: occluded ? tagOf(hit) : null,
                };
              })()
            : null;

        const bNav = document.querySelector('[data-testid="mobile-bottom-nav"]');
        const bottomNavVisible = bNav ? isVisible(bNav) : false;

        // Visible interactive elements (strictly excluding closed <details>, .sr-only, prose links).
        const interactive = [
          ...scope.querySelectorAll(
            'button, a[href], input:not([type="hidden"]), select, textarea, [role="tab"], [role="radio"], [role="switch"], [role="button"]',
          ),
        ]
          .filter((el) => el instanceof HTMLElement && isVisible(el))
          .filter((el) => {
            if (el.closest('.read p, .read div > p')) return false;
            if (el.classList.contains('sr-only')) return false;
            const cr = clippedRect(el);
            return cr.width >= 4 && cr.height >= 4 && cr.bottom >= vvTop && cr.top <= effBottom && cr.right >= 0 && cr.left <= vw;
          });

        const isEmbeddedInputAdornment = (a, b) => {
          const pair =
            a.tagName === 'INPUT' && b.tagName === 'BUTTON'
              ? [a, b]
              : b.tagName === 'INPUT' && a.tagName === 'BUTTON'
                ? [b, a]
                : null;
          if (!pair) return false;
          const [inp, btn] = pair;
          if (inp.parentElement !== btn.parentElement) return false;
          const btnStyle = getComputedStyle(btn);
          if (btnStyle.position !== 'absolute') return false;
          const inpStyle = getComputedStyle(inp);
          const pr = parseFloat(inpStyle.paddingRight) || 0;
          const pl = parseFloat(inpStyle.paddingLeft) || 0;
          const ir = inp.getBoundingClientRect();
          const br = btn.getBoundingClientRect();
          const inRightPad = pr >= 20 && br.left >= ir.right - pr - 2 && br.right <= ir.right + 2;
          const inLeftPad = pl >= 20 && br.right <= ir.left + pl + 2 && br.left >= ir.left - 2;
          return inRightPad || inLeftPad;
        };

        const isFabOverFeedArticle = (a, b) => {
          const isFab = (el) => el.getAttribute('data-testid') === 'forum-fab-new-thread';
          return (isFab(a) && Boolean(b.closest('article'))) || (isFab(b) && Boolean(a.closest('article')));
        };

        const overlaps = [];
        for (let i = 0; i < Math.min(interactive.length, 60); i += 1) {
          const a = interactive[i];
          const ca = clippedRect(a);
          for (let j = i + 1; j < Math.min(interactive.length, 60); j += 1) {
            const b = interactive[j];
            if (a.contains(b) || b.contains(a)) continue;
            if (isEmbeddedInputAdornment(a, b)) continue;
            if (isFabOverFeedArticle(a, b)) continue;
            const cb = clippedRect(b);
            const ox = Math.min(ca.right, cb.right) - Math.max(ca.left, cb.left);
            const oy = Math.min(ca.bottom, cb.bottom) - Math.max(ca.top, cb.top);
            if (ox > 4 && oy > 4 && ox * oy > 80) {
              const mx = (Math.max(ca.left, cb.left) + Math.min(ca.right, cb.right)) / 2;
              const my = (Math.max(ca.top, cb.top) + Math.min(ca.bottom, cb.bottom)) / 2;
              const topEl = document.elementFromPoint(mx, my);
              if (topEl && (a.contains(topEl) || b.contains(topEl))) {
                overlaps.push({ a: tagOf(a), b: tagOf(b), area: Math.round(ox * oy) });
              }
            }
            if (overlaps.length >= 6) break;
          }
          if (overlaps.length >= 6) break;
        }

        const tinyTargets = interactive
          .filter((el) => {
            const r = el.getBoundingClientRect();
            return r.width < 28 || r.height < 28;
          })
          .map((el) => {
            const r = el.getBoundingClientRect();
            return { el: tagOf(el), w: round(r.width), h: round(r.height) };
          });

        const ctaChecks = ctaSelectors.map((sel) => {
          const el = scope.querySelector(sel) || document.querySelector(sel);
          if (!el || !isVisible(el)) return { selector: sel, found: false, inEffVp: false, rect: null, clippedH: 0 };
          const cr = clippedRect(el);
          return {
            selector: sel,
            found: true,
            inEffVp: cr.height >= 12 && cr.raw.top >= vvTop - 1 && cr.raw.bottom <= effBottom + 1,
            clippedH: round(cr.height),
            rect: cr.raw,
          };
        });

        const dlgRect = dlg
          ? (() => {
              const r = dlg.getBoundingClientRect();
              return {
                top: round(r.top),
                bottom: round(r.bottom),
                width: round(r.width),
                height: round(r.height),
                clippedBottom: r.bottom > effBottom + 1,
                overflowX: dlg.scrollWidth > dlg.clientWidth + 1,
              };
            })()
          : null;

        const drawerRect = drw
          ? (() => {
              const r = drw.getBoundingClientRect();
              return {
                top: round(r.top),
                bottom: round(r.bottom),
                width: round(r.width),
                height: round(r.height),
                clippedBottom: r.bottom > effBottom + 1,
                overflowX: drw.scrollWidth > drw.clientWidth + 1,
              };
            })()
          : null;

        // Specialized W8 checks
        const floorSheet = document.querySelector('[data-testid="floor-comments-sheet"]');
        const floorReplyVisibleH = floorSheet
          ? (() => {
              const scroller = floorSheet.querySelector('.overflow-y-auto');
              const footer = floorSheet.querySelector('footer');
              const sortBar = floorSheet.querySelector('[aria-label="楼中楼排序"]')?.closest('div.sticky, div.flex');
              if (!scroller) return null;
              const sr = scroller.getBoundingClientRect();
              const bottomLimit = Math.min(sr.bottom, footer ? footer.getBoundingClientRect().top : effBottom, effBottom);
              const topStart = sortBar ? sortBar.getBoundingClientRect().bottom : sr.top;
              return round(Math.max(0, bottomLimit - topStart));
            })()
          : null;

        const profileTabEl = drw?.querySelector('[data-testid^="profile-tab-"]');
        const profileTabVisibleH = profileTabEl
          ? (() => {
              const cr = clippedRect(profileTabEl);
              const clampedBottom = Math.min(cr.bottom, effBottom);
              return round(Math.max(0, clampedBottom - cr.top));
            })()
          : null;

        const replySheet = document.querySelector('[data-testid="reply-composer-sheet"]');
        const quickEmojiVis = replySheet ? isVisible(replySheet.querySelector('[aria-label="常用贴吧表情"]')) : false;
        const allEmojiVis = replySheet ? isVisible(replySheet.querySelector('[aria-label="全部经典贴吧表情"]')) : false;
        const hasDesktopShortcutHint = replySheet ? replySheet.innerText.includes('⌘/Ctrl+Enter') : false;

        const qrImg = dlg
          ? [...dlg.querySelectorAll('img')].find((img) => {
              if (!isVisible(img)) return false;
              const r = img.getBoundingClientRect();
              return r.width >= 80 && r.height >= 80;
            })
          : null;
        const qrRect = qrImg
          ? (() => {
              const cr = clippedRect(qrImg);
              return {
                rawH: cr.raw.height,
                visH: round(Math.max(0, Math.min(cr.bottom, effBottom) - Math.max(cr.top, vvTop))),
                clippedBottom: cr.raw.bottom > effBottom + 1,
              };
            })()
          : null;

        const memInp = drw?.querySelector('[data-testid="assistant-memory-panel"] input[type="text"]');
        const memInpW = memInp && isVisible(memInp) ? Math.round(memInp.getBoundingClientRect().width) : null;

        return {
          vp: { w: vw, h: vh, vvH: round(vvH), vvTop: round(vvTop), effBottom: round(effBottom) },
          docOverflow: document.documentElement.scrollWidth > vw + 1,
          docScrollW: document.documentElement.scrollWidth,
          scopeOverflowX: scope.scrollWidth > scope.clientWidth + 2,
          bottomNavVisible,
          dlgRect,
          drawerRect,
          focusInfo,
          ctaChecks,
          overlaps,
          tinyCount: tinyTargets.length,
          tinyTargets: tinyTargets.slice(0, 6),
          floorReplyVisibleH,
          profileTabVisibleH,
          duplicateEmojiRow: quickEmojiVis && allEmojiVis,
          hasDesktopShortcutHint,
          qrRect,
          memInpW,
        };
      },
      { scopeSelector, ctaSelectors },
    );

    const reasons = [];
    if (metrics.docOverflow) reasons.push(`DOC_OVERFLOW(${metrics.docScrollW}>${metrics.vp.w})`);
    if (metrics.scopeOverflowX) reasons.push('SCOPE_OVERFLOW_X');
    if (metrics.dlgRect?.clippedBottom) {
      reasons.push(`DIALOG_CLIPPED_BOTTOM(${metrics.dlgRect.bottom}>${metrics.vp.effBottom})`);
    }
    if (metrics.dlgRect?.overflowX) reasons.push('DIALOG_OVERFLOW_X');
    if (metrics.drawerRect?.clippedBottom) {
      reasons.push(`DRAWER_CLIPPED_BOTTOM(${metrics.drawerRect.bottom}>${metrics.vp.effBottom})`);
    }
    if (metrics.drawerRect?.overflowX) reasons.push('DRAWER_OVERFLOW_X');
    if (metrics.overlaps.length > 0) {
      const first = metrics.overlaps[0];
      reasons.push(`OVERLAP(${first.a} vs ${first.b}, ${first.area}px2)`);
    }
    for (const cta of metrics.ctaChecks) {
      if (!cta.found) reasons.push(`CTA_MISSING(${cta.selector})`);
      else if (!cta.inEffVp) reasons.push(`CTA_OUT_OF_VIEW(${cta.selector}, ${cta.rect.top}..${cta.rect.bottom} vs 0..${metrics.vp.effBottom})`);
    }
    const overlayActive = Boolean(metrics.dlgRect || metrics.drawerRect);
    if (expectFocus) {
      if (!metrics.focusInfo?.isEditable) reasons.push('FOCUS_LOST');
      else if (!metrics.focusInfo.inEffVp) {
        reasons.push(`FOCUS_OUT_OF_VIEW(${metrics.focusInfo.rect.top}..${metrics.focusInfo.rect.bottom} vs ${metrics.vp.vvTop}..${metrics.vp.effBottom})`);
      } else if (metrics.focusInfo.occluded) {
        reasons.push(`FOCUS_OCCLUDED(${metrics.focusInfo.occluder})`);
      }
      if (!overlayActive && metrics.bottomNavVisible && metrics.vp.vvH < 520) {
        reasons.push(`BOTTOM_NAV_VISIBLE_IME(vv=${metrics.vp.vvH})`);
      }
    } else if (checkBottomNavHidden && !overlayActive && metrics.bottomNavVisible && metrics.vp.vvH < 520) {
      reasons.push(`BOTTOM_NAV_VISIBLE_IME(vv=${metrics.vp.vvH})`);
    }
    if (minFloorReplyHeight > 0 && metrics.floorReplyVisibleH !== null && metrics.floorReplyVisibleH < minFloorReplyHeight) {
      reasons.push(`FLOOR_REPLY_HEIGHT_LOW(${metrics.floorReplyVisibleH}px<${minFloorReplyHeight}px)`);
    }
    if (minProfileTabHeight > 0 && metrics.profileTabVisibleH !== null && metrics.profileTabVisibleH < minProfileTabHeight) {
      reasons.push(`PROFILE_TAB_HEIGHT_LOW(${metrics.profileTabVisibleH}px<${minProfileTabHeight}px)`);
    }
    if (checkDuplicateEmoji && metrics.duplicateEmojiRow) {
      reasons.push('DUPLICATE_EMOJI_ROW');
    }
    if (checkNoDesktopShortcutHint && metrics.hasDesktopShortcutHint) {
      reasons.push('DESKTOP_SHORTCUT_HINT_ON_TOUCH');
    }
    if (minInputWidth > 0 && metrics.memInpW !== null && metrics.memInpW < minInputWidth) {
      reasons.push(`INPUT_CRUSHED(${metrics.memInpW}px<${minInputWidth}px)`);
    }
    if (opts.checkTouchTargets && metrics.tinyCount > 0) {
      reasons.push(`TINY_TARGETS_LT28(${metrics.tinyCount})`);
    }
    if (extraAssert) {
      const extra = extraAssert(metrics);
      if (extra) reasons.push(extra);
    }

    const status = reasons.length > 0 ? 'FAIL' : 'PASS';
    const shouldShot =
      opts.shots === 'all' || (opts.shots === 'fail' && status === 'FAIL') || (opts.shots === 'key' && (keyShot || status === 'FAIL'));
    const vpLabel =
      metrics.vp.vvH < metrics.vp.h - 1 ? `${metrics.vp.w}x${metrics.vp.h}(vv=${metrics.vp.vvH})` : `${metrics.vp.w}x${metrics.vp.h}`;
    const screenshot = shouldShot
      ? await takeShot(page, `${suite}_${id}`, {
          route: suite,
          viewport: vpLabel,
          state: id,
        })
      : null;
    checks.push({
      id,
      suite,
      viewport: vpLabel,
      vvHeight: metrics.vp.vvH,
      status,
      reasons,
      summary: summary || (metrics.tinyCount ? `tiny<28=${metrics.tinyCount}` : 'ok'),
      metrics,
      screenshot,
    });
    console.log(`[${status}] ${suite}/${id} (${vpLabel})${reasons.length ? ' :: ' + reasons.join(' | ') : ''}${screenshot ? ` -> ${screenshot}` : ''}`);
    return metrics;
  }

  async function runSuite(suite, fn) {
    if (!shouldRun(suite)) return;
    console.log(`\n=== Suite: ${suite} ===`);
    try {
      await fn();
    } catch (e) {
      const msg = String(e?.message || e).split('\n')[0];
      checks.push({ id: `${suite}_suite_error`, suite, viewport: '-', vvHeight: null, status: 'FAIL', reasons: [`SUITE_ERROR(${msg})`], summary: msg, metrics: null, screenshot: null });
      console.error(`[FAIL] ${suite}/${suite}_suite_error :: ${msg}`);
    }
  }

  try {
    console.log(`Starting guarded tieba-prime (${binPath}) on 127.0.0.1:${apiPort}`);
    console.log(`Isolated data copy: ${tmpDataDir} (source untouched; secrets never logged)`);
    console.log(`Web dist: ${webDistDir} on 127.0.0.1:${webPort}`);
    console.log(`Playwright: ${playwrightSource}${chromiumExec ? ` (browser: ${chromiumExec})` : ''}`);

    // Build child env with forced TEST_GUARD and stripped write allowlists.
    const childEnv = { ...process.env };
    delete childEnv.TIEBA_PRIME_TEST_ALLOWED_FIDS;
    delete childEnv.TIEBA_PRIME_TEST_ALLOWED_TARGETS;
    delete childEnv.TIEBA_PRIME_TEST_BDUSS;
    delete childEnv.TIEBA_PRIME_TEST_STOKEN;
    childEnv.TIEBA_PRIME_TEST_GUARD = '1';
    childEnv.TIEBA_PRIME_TEST_MODE = '1';
    childEnv.TIEBA_PRIME_NO_OPEN = '1';
    childEnv.TIEBA_PRIME_LOCAL_TOKEN = localToken;

    apiProc = spawn(binPath, ['--host', '127.0.0.1', '--port', String(apiPort), '--data-dir', tmpDataDir], {
      env: childEnv,
      stdio: ['ignore', apiLogFd, apiLogFd],
    });

    const health = await waitForHealth(apiBase, localToken);
    console.log(`Health OK: test_guard_active=${health.test_guard_active}, db_kind=${health.db_kind}, fixture_mode=${health.fixture_mode}`);

    staticServer = await startStaticServer(webDistDir, webPort);

    browser = await chromium.launch({
      headless: true,
      ...(chromiumExec ? { executablePath: chromiumExec } : {}),
    });

    const context = await browser.newContext({
      viewport: { width: 360, height: 800 },
      hasTouch: true,
      isMobile: true,
      deviceScaleFactor: 2,
      colorScheme: opts.theme,
    });

    await context.addInitScript(RUNTIME_EVENT_TRACER_INIT_SCRIPT);
    await context.addInitScript(
      ({ apiBase, wsUrl, localToken, dataDirLabel, theme }) => {
        try {
          window.localStorage.setItem('tp.theme', theme);
          document.documentElement.dataset.theme = theme;
          document.documentElement.classList.toggle('dark', theme === 'dark');
        } catch {
          // ignore
        }
        window.__TAURI_INTERNALS__ = {
          invoke: async (cmd) => {
            if (cmd === 'get_local_server_info') {
              return {
                base_url: apiBase,
                ws_url: wsUrl,
                local_token: localToken,
                port: Number(new URL(apiBase).port),
                mode: 'mobile_local',
                data_dir: dataDirLabel,
                version: '0.1.0',
                running: true,
              };
            }
            if (cmd === 'take_pending_deep_link') return { deepLink: null, pending: [] };
            if (cmd === 'plugin:tieba-bridge|get_patrol_service_status') {
              return { running: false, notificationPermission: true, ignoringBatteryOptimizations: true };
            }
            return { ok: true };
          },
          transformCallback: () => 0,
        };

        // Simulates iOS / WKWebView / overlays-content visualViewport-only IME shrink.
        const realVV = window.visualViewport;
        if (realVV) {
          let fakeH = null;
          let fakeTop = 0;
          const origH = Object.getOwnPropertyDescriptor(VisualViewport.prototype, 'height');
          const origTop = Object.getOwnPropertyDescriptor(VisualViewport.prototype, 'offsetTop');
          Object.defineProperty(realVV, 'height', {
            configurable: true,
            get() {
              return fakeH !== null ? fakeH : origH.get.call(this);
            },
          });
          Object.defineProperty(realVV, 'offsetTop', {
            configurable: true,
            get() {
              return fakeH !== null ? fakeTop : origTop.get.call(this);
            },
          });
          window.__setFakeVV = (h, top = 0) => {
            fakeH = h;
            fakeTop = top;
            realVV.dispatchEvent(new Event('resize'));
            realVV.dispatchEvent(new Event('scroll'));
          };
          window.__resetFakeVV = () => {
            if (fakeH !== null) {
              fakeH = null;
              fakeTop = 0;
              realVV.dispatchEvent(new Event('resize'));
              realVV.dispatchEvent(new Event('scroll'));
            }
          };
        }
      },
      { apiBase, wsUrl, localToken, dataDirLabel: tmpDataDir, theme: opts.theme },
    );

    const tracker = createScenarioTracker({ apiBase, outDir });

    let page = await context.newPage();
    page.setDefaultTimeout(9000);

    // Second safety net: deny-by-default abort interceptor on mutating requests.
    await attachPageGuardAndListeners(page, {
      apiBase,
      allowedMutatingApiRe: ALLOWED_MUTATING_API_RE,
      baiduHostRe: BAIDU_HOST_RE,
      blockedRequests,
      consoleErrors,
      pageErrors,
      apiErrors,
      tracker,
    });

    await page.goto(`${appOrigin}/`, { waitUntil: 'domcontentloaded' });
    await wait(page, 2200);
    const agreeBtn = page.locator('button:has-text("已知悉并同意继续")').first();
    if (await agreeBtn.isVisible().catch(() => false)) {
      await agreeBtn.tap();
      await wait(page, 1600);
    }
    await page.waitForSelector('main:not([aria-hidden="true"]) article', { timeout: 15000 }).catch(() => {});
    await wait(page, 600);

    // ------------------------------------------------------------------
    // Suite 1: Home & Forums browsing + narrow-screen overflow
    // ------------------------------------------------------------------
    await runSuite('home', async () => {
      await tapRootTab(page, 'home');
      await audit(page, 'home', 'home_360x800', { keyShot: true });
      await setViewport(page, 390, 844);
      await audit(page, 'home', 'home_390x844');
      await setViewport(page, 800, 360);
      await audit(page, 'home', 'home_landscape_800x360', { keyShot: true });
      await setViewport(page, 360, 800);

      await tapRootTab(page, 'forums');
      await wait(page, 1000);
      await audit(page, 'home', 'forums_hub_360x800', { keyShot: true });

      const hubInp = activeMain(page).locator('input[type="search"], input[type="text"]').first();
      if (await hubInp.isVisible().catch(() => false)) {
        await focusViaTap(page, hubInp);
        await setViewport(page, 360, 390);
        await audit(page, 'home', 'forums_filter_ime_360x390', { expectFocus: true });
        await setViewport(page, 360, 800);
        await page.evaluate(() => document.activeElement?.blur?.());
      }

      const forumBtn = activeMain(page)
        .locator('button:has-text("小王避难所"), a:has-text("小王避难所")')
        .first()
        .or(activeMain(page).locator('button:has-text("吧")').first())
        .first();
      if (await forumBtn.isVisible().catch(() => false)) {
        await forumBtn.tap();
        await wait(page, 1800);
        await audit(page, 'home', 'forum_feed_360x800', { keyShot: true });
        await setViewport(page, 800, 360);
        await audit(page, 'home', 'forum_feed_landscape_800x360');
        await setViewport(page, 360, 800);
      } else {
        recordSkip('home', 'forum_feed_360x800', '360x800', 'No forum item found');
      }
    });

    // ------------------------------------------------------------------
    // Suite 2: Thread detail + FloorCommentsSheet + ReplyComposerSheet + NewThreadModal
    // ------------------------------------------------------------------
    await runSuite('thread', async () => {
      // NewThreadModal via forum FAB
      await tapRootTab(page, 'forums');
      await wait(page, 900);
      const xw = activeMain(page)
        .locator('button:has-text("小王避难所"), a:has-text("小王避难所")')
        .first();
      if (await xw.isVisible().catch(() => false)) {
        await xw.tap();
        await wait(page, 1800);
        const fab = page.locator('[data-testid="forum-fab-new-thread"]').first();
        if (await fab.isVisible().catch(() => false)) {
          await fab.tap();
          await wait(page, 500);
          await audit(page, 'thread', 'new_thread_360x800', {
            keyShot: true,
            ctaSelectors: ['[data-testid="new-thread-submit"]'],
          });
          const titleInp = page.locator('[data-testid="new-thread-title"]').first();
          const contentInp = page.locator('[data-testid="new-thread-content"]').first();
          if (await titleInp.isVisible().catch(() => false)) {
            await focusViaTap(page, titleInp);
            await setViewport(page, 360, 390);
            await audit(page, 'thread', 'new_thread_title_ime_360x390', {
              expectFocus: true,
              ctaSelectors: ['[data-testid="new-thread-submit"]'],
            });
          }
          if (await contentInp.isVisible().catch(() => false)) {
            await focusViaTap(page, contentInp);
            await setViewport(page, 360, 390);
            await audit(page, 'thread', 'new_thread_content_ime_360x390', {
              expectFocus: true,
              keyShot: true,
              ctaSelectors: ['[data-testid="new-thread-submit"]'],
            });
            await setViewport(page, 360, 340);
            await audit(page, 'thread', 'new_thread_ime_360x340', {
              expectFocus: true,
              ctaSelectors: ['[data-testid="new-thread-submit"]'],
            });
            await setViewport(page, 360, 800);
            await focusViaTap(page, contentInp);
            await setVisualViewportOnly(page, 390);
            await audit(page, 'thread', 'new_thread_ios_vv_390', {
              expectFocus: true,
              keyShot: true,
              ctaSelectors: ['[data-testid="new-thread-submit"]'],
            });
            await resetVisualViewportOnly(page);
            await setViewport(page, 800, 360);
            await audit(page, 'thread', 'new_thread_landscape_800x360', {
              ctaSelectors: ['[data-testid="new-thread-submit"]'],
            });
            await setViewport(page, 360, 800);
          }
          await dismissDialogs(page);
        } else {
          recordSkip('thread', 'new_thread_modal', '360x800', 'forum-fab-new-thread not visible');
        }
      } else {
        recordSkip('thread', 'new_thread_modal', '360x800', 'No forum available to open NewThreadModal');
      }

      // Thread detail + FloorCommentsSheet + ReplyComposerSheet
      await tapRootTab(page, 'home');
      await wait(page, 700);
      const arts = await activeMain(page).locator('article').all();
      let openedFloorSheet = false;
      let openedThread = false;

      for (let i = 0; i < Math.min(arts.length, 6); i += 1) {
        const heading = arts[i].locator('h3, h2, p.font-semibold, a').first();
        if (!(await heading.isVisible().catch(() => false))) continue;
        await heading.tap().catch(() => {});
        await wait(page, 1800);
        if (i === 0) {
          openedThread = true;
          await audit(page, 'thread', 'thread_detail_360x800', { keyShot: true });
          await setViewport(page, 800, 360);
          await audit(page, 'thread', 'thread_detail_landscape_800x360');
          await setViewport(page, 360, 800);
        }
        const openSub = activeMain(page).locator('[data-testid="post-open-comments"]').first();
        if (await openSub.isVisible().catch(() => false)) {
          await openSub.scrollIntoViewIfNeeded().catch(() => {});
          await wait(page, 200);
          await openSub.tap();
          await wait(page, 900);
          if (await page.locator('[data-testid="floor-comments-sheet"]').isVisible().catch(() => false)) {
            openedFloorSheet = true;
            await audit(page, 'thread', 'floor_comments_360x800', {
              keyShot: true,
              ctaSelectors: ['[data-testid="sheet-quick-reply-btn"]'],
            });
            await setViewport(page, 360, 390);
            await audit(page, 'thread', 'floor_comments_ime_360x390', {
              keyShot: true,
              ctaSelectors: ['[data-testid="sheet-quick-reply-btn"]'],
              minFloorReplyHeight: 60,
            });
            await setViewport(page, 360, 340);
            await audit(page, 'thread', 'floor_comments_ime_360x340', {
              ctaSelectors: ['[data-testid="sheet-quick-reply-btn"]'],
              minFloorReplyHeight: 40,
            });
            await setViewport(page, 800, 360);
            await audit(page, 'thread', 'floor_comments_landscape_800x360', {
              keyShot: true,
              ctaSelectors: ['[data-testid="sheet-quick-reply-btn"]'],
              minFloorReplyHeight: 60,
            });
            await setViewport(page, 360, 800);

            // Open ReplyComposerSheet from FloorCommentsSheet quick reply button
            const qr = page.locator('[data-testid="sheet-quick-reply-btn"]').first();
            if (await qr.isVisible().catch(() => false)) {
              await qr.tap();
              await wait(page, 500);
            }
            break;
          }
        }
        if (i < Math.min(arts.length, 6) - 1) await goBackMobile(page);
      }

      if (!openedThread) {
        recordSkip('thread', 'thread_detail_360x800', '360x800', 'No article card available on Home');
      }
      if (!openedFloorSheet) {
        recordSkip('thread', 'floor_comments_sheet', '360x390', 'No thread with visible sub-comments found in top 6');
      }

      // If ReplyComposerSheet not yet open, try bottom reply trigger on current thread
      if (!(await page.locator('[data-testid="reply-composer-sheet"]').isVisible().catch(() => false))) {
        const replyTrigger = activeMain(page)
          .locator('button:has-text("写回复"), button:has-text("说点什么"), button:has-text("回复楼主"), button[aria-label="回复"]')
          .first();
        if (await replyTrigger.isVisible().catch(() => false)) {
          await replyTrigger.tap();
          await wait(page, 500);
        }
      }

      if (await page.locator('[data-testid="reply-composer-sheet"]').isVisible().catch(() => false)) {
        const ta = page.locator('[data-testid="reply-composer-textarea"]').first();
        await audit(page, 'thread', 'reply_composer_360x800', {
          ctaSelectors: ['[data-testid="reply-composer-submit"]'],
        });
        await focusViaTap(page, ta);
        await setViewport(page, 360, 390);
        await audit(page, 'thread', 'reply_composer_ime_360x390', {
          expectFocus: true,
          keyShot: true,
          ctaSelectors: ['[data-testid="reply-composer-submit"]'],
        });
        const expandEmoji = page.locator('[data-testid="reply-composer-sheet"] button[aria-label="展开全部表情"]').first();
        if (await expandEmoji.isVisible().catch(() => false)) {
          await expandEmoji.tap();
          await wait(page, 250);
          await audit(page, 'thread', 'reply_composer_emoji_ime_360x390', {
            keyShot: true,
            checkDuplicateEmoji: true,
            ctaSelectors: ['[data-testid="reply-composer-submit"]'],
          });
          await setViewport(page, 800, 360);
          await audit(page, 'thread', 'reply_composer_emoji_landscape_800x360', {
            checkDuplicateEmoji: true,
            checkNoDesktopShortcutHint: true,
            ctaSelectors: ['[data-testid="reply-composer-submit"]'],
          });
          await setViewport(page, 360, 800);
          const collapseEmoji = page.locator('[data-testid="reply-composer-sheet"] button[aria-label="收起表情面板"]').first();
          if (await collapseEmoji.isVisible().catch(() => false)) {
            await collapseEmoji.tap();
            await wait(page, 200);
          }
        }
        await focusViaTap(page, ta);
        await setVisualViewportOnly(page, 390);
        await audit(page, 'thread', 'reply_composer_ios_vv_390', {
          expectFocus: true,
          keyShot: true,
          ctaSelectors: ['[data-testid="reply-composer-submit"]'],
        });
        await resetVisualViewportOnly(page);
        await dismissDialogs(page);
      } else {
        recordSkip('thread', 'reply_composer_sheet', '360x390', 'ReplyComposerSheet trigger not found');
      }
    });

    // ------------------------------------------------------------------
    // Suite 3: Global Search in 360x390 IME + iOS visualViewport
    // ------------------------------------------------------------------
    await runSuite('search', async () => {
      await tapRootTab(page, 'home');
      const searchBtn = page.locator('[data-testid="mobile-search-btn"], button[aria-label="搜索"]').first();
      if (!(await searchBtn.isVisible().catch(() => false))) {
        recordSkip('search', 'search_page', '360x800', 'Search button not visible');
        return;
      }
      await searchBtn.tap();
      await wait(page, 700);
      await audit(page, 'search', 'search_empty_360x800', { keyShot: true });

      const inp = activeMain(page).locator('input[type="search"], input[type="text"]').first();
      if (await inp.isVisible().catch(() => false)) {
        await focusViaTap(page, inp);
        await setViewport(page, 360, 390);
        await audit(page, 'search', 'search_empty_ime_360x390', { expectFocus: true, keyShot: true });
        await inp.fill('贴吧');
        await wait(page, 250);
        await audit(page, 'search', 'search_typing_ime_360x390', { expectFocus: true });
        await setViewport(page, 360, 800);
        await focusViaTap(page, inp);
        await setVisualViewportOnly(page, 390);
        await audit(page, 'search', 'search_ios_vv_390', { expectFocus: true, checkBottomNavHidden: true });
        await resetVisualViewportOnly(page);
        await inp.press('Enter');
        await wait(page, 1800);
        await page.evaluate(() => document.activeElement?.blur?.());
        await audit(page, 'search', 'search_results_360x800');
        await setViewport(page, 800, 360);
        await audit(page, 'search', 'search_landscape_800x360');
        await setViewport(page, 360, 800);
      } else {
        recordSkip('search', 'search_ime', '360x390', 'Search input not found');
      }
    });

    // ------------------------------------------------------------------
    // Suite 4: ProfileDrawer (self + other user tabs + 800x360 landscape)
    // ------------------------------------------------------------------
    await runSuite('profile', async () => {
      await tapRootTab(page, 'mine');
      await wait(page, 600);
      const pc = page.locator('[data-testid="mine-profile-card"]').first();
      if (await pc.isVisible().catch(() => false)) {
        await pc.tap();
        await wait(page, 1600);
        const aside = page.locator('aside:visible').last();
        if (await aside.count().catch(() => 0)) {
          await audit(page, 'profile', 'self_profile_360x800', { keyShot: true, scopeSelector: 'drawer' });
          for (const lbl of ['贴子', '关注的吧', '分析']) {
            const tab = aside.locator(`[role="radio"][aria-label="${lbl}"], [role="radio"]:has-text("${lbl}")`).first();
            if (await tab.isVisible().catch(() => false)) {
              await tab.scrollIntoViewIfNeeded().catch(() => {});
              await tab.tap().catch(() => {});
              await wait(page, 650);
            }
          }
          await setViewport(page, 800, 360);
          await audit(page, 'profile', 'self_profile_landscape_800x360', {
            keyShot: true,
            scopeSelector: 'drawer',
            minProfileTabHeight: 80,
          });
          await setViewport(page, 360, 800);
          await closeDrawer(page);
        } else {
          recordSkip('profile', 'self_profile', '360x800', 'ProfileDrawer <aside> did not open after tapping mine-profile-card');
        }
      } else {
        recordSkip('profile', 'self_profile', '360x800', 'mine-profile-card not visible');
      }

      // Open another user's profile from managed forum feed if available
      await tapRootTab(page, 'forums');
      await wait(page, 900);
      const forum = activeMain(page).locator('button:has-text("小王避难所"), a:has-text("小王避难所")').first();
      if (await forum.isVisible().catch(() => false)) {
        await forum.tap();
        await wait(page, 1800);
        const authorBtn = activeMain(page).locator('article button').first();
        if (await authorBtn.isVisible().catch(() => false)) {
          await authorBtn.tap();
          await wait(page, 1500);
          const aside = page.locator('aside:visible').last();
          if (await aside.count().catch(() => 0)) {
            await audit(page, 'profile', 'other_profile_360x800', { scopeSelector: 'drawer' });
            const modTab = aside.locator('[role="radio"][aria-label*="管理"], [role="radio"]:has-text("管理")').first();
            if (await modTab.isVisible().catch(() => false)) {
              await modTab.scrollIntoViewIfNeeded().catch(() => {});
              await modTab.tap().catch(() => {});
              await wait(page, 900);
              const reasonInp = aside.locator('input[type="text"], textarea').first();
              if (await reasonInp.isVisible().catch(() => false)) {
                await focusViaTap(page, reasonInp);
                await setViewport(page, 360, 390);
                await audit(page, 'profile', 'other_mod_ime_360x390', { expectFocus: true, scopeSelector: 'drawer' });
                await setViewport(page, 360, 800);
                await focusViaTap(page, reasonInp);
                await setVisualViewportOnly(page, 390);
                await audit(page, 'profile', 'other_mod_ios_vv_390', { expectFocus: true, scopeSelector: 'drawer' });
                await resetVisualViewportOnly(page);
              }
              await setViewport(page, 800, 360);
              await audit(page, 'profile', 'other_mod_landscape_800x360', {
                keyShot: true,
                scopeSelector: 'drawer',
                minProfileTabHeight: 80,
              });
              await setViewport(page, 360, 800);
            }
            await closeDrawer(page);
          } else {
            recordSkip('profile', 'other_profile', '360x800', 'Other user ProfileDrawer did not open from first article button');
          }
        }
      }
    });

    // ------------------------------------------------------------------
    // Suite 5: ModHub / DailyPatrolPanel / Inbox / BatchBanPane /
    //          TeachKnowledgeModal (closed <details> ignored!) / RulesAdvancedView
    // ------------------------------------------------------------------
    await runSuite('modhub', async () => {
      await tapRootTab(page, 'mine');
      const modBtn = page.locator('[data-testid="mine-open-modhub"]').first();
      if (!(await modBtn.isVisible().catch(() => false))) {
        recordSkip('modhub', 'modhub_index', '360x800', 'mine-open-modhub not visible');
        return;
      }
      await modBtn.tap();
      await wait(page, 800);
      await audit(page, 'modhub', 'modhub_360x800', { keyShot: true });

      // Inbox
      const inboxBtn = activeMain(page).locator('button:has-text("待审箱")').first();
      if (await inboxBtn.isVisible().catch(() => false)) {
        await inboxBtn.tap();
        await wait(page, 800);
        await audit(page, 'modhub', 'inbox_360x800');
        await goBackMobile(page);
      }

      // BatchBanPane + LoopBan modal
      const batchBtn = activeMain(page).locator('button:has-text("批量封禁与循封")').first();
      if (await batchBtn.isVisible().catch(() => false)) {
        await batchBtn.tap();
        await wait(page, 800);
        await audit(page, 'modhub', 'batch_360x800');
        const bInp = activeMain(page).locator('textarea, input[type="text"]').first();
        if (await bInp.isVisible().catch(() => false)) {
          await focusViaTap(page, bInp);
          await setViewport(page, 360, 390);
          await audit(page, 'modhub', 'batch_ban_ime_360x390', { expectFocus: true, keyShot: true });
          await setViewport(page, 360, 340);
          await audit(page, 'modhub', 'batch_ban_ime_360x340', { expectFocus: true });
          await setViewport(page, 360, 800);
          await page.evaluate(() => document.activeElement?.blur?.());
        }
        const loopTab = activeMain(page)
          .locator('[role="tab"]:has-text("循封"), [role="tab"]:has-text("循环封禁"), button:has-text("循封"), button:has-text("循环封禁")')
          .first();
        if (await loopTab.isVisible().catch(() => false)) {
          await loopTab.tap();
          await wait(page, 500);
          const addLoop = activeMain(page).locator('button:has-text("添加循封")').first();
          if (await addLoop.isVisible().catch(() => false)) {
            await addLoop.tap();
            await wait(page, 400);
            const li = page.locator('dialog[open] input[type="text"]').first();
            if (await li.isVisible().catch(() => false)) {
              await focusViaTap(page, li);
              await setViewport(page, 360, 390);
              await audit(page, 'modhub', 'loopban_modal_ime_360x390', { expectFocus: true });
              await setViewport(page, 360, 800);
              await focusViaTap(page, li);
              await setVisualViewportOnly(page, 390);
              await audit(page, 'modhub', 'loopban_modal_ios_vv_390', { expectFocus: true });
              await resetVisualViewportOnly(page);
            }
            await dismissDialogs(page);
          }
        }
        await goBackMobile(page);
      }

      // DailyPatrolPanel + TeachKnowledgeModal + RulesAdvancedView
      const patrolBtn = activeMain(page).locator('button:has-text("自动巡检与吧规")').first();
      if (await patrolBtn.isVisible().catch(() => false)) {
        await patrolBtn.tap();
        await wait(page, 1000);
        await audit(page, 'modhub', 'patrol_360x800');
        const sumInp = page.locator('[data-testid="forum-summary-input"]').first();
        if (await sumInp.isVisible().catch(() => false)) {
          await focusViaTap(page, sumInp);
          await setViewport(page, 360, 390);
          await audit(page, 'modhub', 'patrol_summary_ime_360x390', { expectFocus: true, keyShot: true });
          await setViewport(page, 360, 800);
          await page.evaluate(() => document.activeElement?.blur?.());
        }

        // TeachKnowledgeModal — closed <details> containing teach-sample-input must NOT trigger overlap!
        const teachBtn = page
          .locator('[data-testid="open-teach-modal-btn"], button:has-text("教 AI"), button:has-text("教一句")')
          .first();
        if (await teachBtn.isVisible().catch(() => false)) {
          await teachBtn.scrollIntoViewIfNeeded().catch(() => {});
          await teachBtn.tap();
          await wait(page, 450);
          await audit(page, 'modhub', 'teach_modal_360x800', {
            keyShot: true,
            ctaSelectors: ['[data-testid="teach-generate-btn"]'],
          });
          const tInp = page.locator('[data-testid="teach-instruction-input"], dialog[open] textarea').first();
          if (await tInp.isVisible().catch(() => false)) {
            await focusViaTap(page, tInp);
            await setViewport(page, 360, 390);
            await audit(page, 'modhub', 'teach_modal_ime_360x390', { expectFocus: true });
            await setViewport(page, 360, 340);
            await audit(page, 'modhub', 'teach_modal_ime_360x340', { expectFocus: true });
            await setViewport(page, 360, 800);
            await focusViaTap(page, tInp);
            await setVisualViewportOnly(page, 390);
            await audit(page, 'modhub', 'teach_modal_ios_vv_390', { expectFocus: true, keyShot: true });
            await resetVisualViewportOnly(page);
            await setViewport(page, 800, 360);
            await audit(page, 'modhub', 'teach_modal_landscape_800x360');
            await setViewport(page, 360, 800);
          }
          await dismissDialogs(page);
        } else {
          recordSkip('modhub', 'teach_modal', '360x800', 'Teach button not visible');
        }

        // RulesAdvancedView
        const advBtn = page.locator('[data-testid="open-rules-advanced"]').first();
        if (await advBtn.isVisible().catch(() => false)) {
          await advBtn.scrollIntoViewIfNeeded().catch(() => {});
          await advBtn.tap();
          await wait(page, 900);
          await audit(page, 'modhub', 'rules_advanced_360x800');
          await setViewport(page, 800, 360);
          await audit(page, 'modhub', 'rules_advanced_landscape_800x360');
          await setViewport(page, 360, 800);
          const backBtn = page.locator('[data-testid="rules-advanced-back"]').first();
          if (await backBtn.isVisible().catch(() => false)) await backBtn.tap().catch(() => {});
        }
      }
    });

    // ------------------------------------------------------------------
    // Suite 6: AI Assistant drawer + AssistantComposer + AssistantMemoryPanel
    // ------------------------------------------------------------------
    await runSuite('assistant', async () => {
      await tapRootTab(page, 'home');
      const openBtn = page.locator('button[aria-label="打开助手"], button[aria-label="助手"]').first();
      if (!(await openBtn.isVisible().catch(() => false))) {
        recordSkip('assistant', 'assistant_drawer', '360x800', 'Assistant trigger not visible');
        return;
      }
      await openBtn.tap();
      await wait(page, 800);
      const aside = page.locator('aside:visible').last();
      await audit(page, 'assistant', 'assistant_360x800', { keyShot: true, scopeSelector: 'drawer' });

      // Memory panel width + IME check
      const memBtn = aside.locator('[data-testid="assistant-memory-btn"]').first();
      if (await memBtn.isVisible().catch(() => false)) {
        await memBtn.tap();
        await wait(page, 500);
        await audit(page, 'assistant', 'assistant_memory_360x800', {
          keyShot: true,
          scopeSelector: 'drawer',
          minInputWidth: 150,
        });
        const memInp = aside.locator('[data-testid="assistant-memory-panel"] input[type="text"]').first();
        if (await memInp.isVisible().catch(() => false)) {
          await focusViaTap(page, memInp);
          await setViewport(page, 360, 390);
          await audit(page, 'assistant', 'assistant_memory_ime_360x390', {
            expectFocus: true,
            keyShot: true,
            scopeSelector: 'drawer',
          });
          await setViewport(page, 360, 800);
        }
        await memBtn.tap();
        await wait(page, 300);
      }

      // Composer IME + iOS visualViewport + landscape
      const chatBox = aside.locator('textarea').first();
      if (await chatBox.isVisible().catch(() => false)) {
        const chatBoxEnabled = await chatBox.isEnabled().catch(() => false);
        if (chatBoxEnabled) await focusViaTap(page, chatBox);
        await setViewport(page, 360, 390);
        await audit(page, 'assistant', 'assistant_composer_ime_360x390', {
          expectFocus: chatBoxEnabled,
          keyShot: true,
          scopeSelector: 'drawer',
          ctaSelectors: ['button[type="submit"]'],
        });
        await setViewport(page, 360, 340);
        await audit(page, 'assistant', 'assistant_composer_ime_360x340', {
          expectFocus: chatBoxEnabled,
          scopeSelector: 'drawer',
          ctaSelectors: ['button[type="submit"]'],
        });
        await setViewport(page, 360, 800);
        if (chatBoxEnabled) await focusViaTap(page, chatBox);
        await setVisualViewportOnly(page, 390);
        await audit(page, 'assistant', 'assistant_ios_vv_390', {
          expectFocus: chatBoxEnabled,
          keyShot: true,
          scopeSelector: 'drawer',
          ctaSelectors: ['button[type="submit"]'],
        });
        await resetVisualViewportOnly(page);
        await setViewport(page, 800, 360);
        await audit(page, 'assistant', 'assistant_landscape_800x360', {
          scopeSelector: 'drawer',
          ctaSelectors: ['button[type="submit"]'],
        });
        await setViewport(page, 360, 800);
      }
      await closeDrawer(page);
    });

    // ------------------------------------------------------------------
    // Suite 7: Messages & DM thread composer in 360x390 IME + iOS VV + rotation
    // ------------------------------------------------------------------
    await runSuite('messages', async () => {
      await tapRootTab(page, 'messages');
      await wait(page, 1400);
      await audit(page, 'messages', 'messages_360x800', { keyShot: true });

      const pmBtn = activeMain(page).locator('button:has-text("私信"), [role="tab"]:has-text("私信")').first();
      if (!(await pmBtn.isVisible().catch(() => false))) {
        recordSkip('messages', 'dm_thread', '360x390', '私信 tab not visible');
        return;
      }
      await pmBtn.tap();
      await wait(page, 2500);
      await audit(page, 'messages', 'pm_list_360x800');

      const contact = activeMain(page).locator('[data-testid="pm-contact-item"]').first();
      if (!(await contact.isVisible().catch(() => false))) {
        recordSkip('messages', 'dm_thread_ime', '360x390', 'No pm-contact-item available');
        return;
      }
      await contact.tap();
      await wait(page, 1200);
      await audit(page, 'messages', 'dm_thread_360x800', { keyShot: true });

      const dmInp = activeMain(page).locator('textarea, input[type="text"]').first();
      if (await dmInp.isVisible().catch(() => false)) {
        await focusViaTap(page, dmInp);
        await setViewport(page, 360, 390);
        await audit(page, 'messages', 'dm_composer_ime_360x390', { expectFocus: true, keyShot: true });
        await setViewport(page, 360, 340);
        await audit(page, 'messages', 'dm_composer_ime_360x340', { expectFocus: true });
        await setViewport(page, 360, 800);
        await focusViaTap(page, dmInp);
        await setVisualViewportOnly(page, 390);
        await audit(page, 'messages', 'dm_composer_ios_vv_390', { expectFocus: true, keyShot: true });
        await resetVisualViewportOnly(page);
        await setViewport(page, 800, 360);
        const dmStillVisible = await activeMain(page).locator('textarea, input[type="text"]').first().isVisible().catch(() => false);
        await audit(page, 'messages', 'dm_landscape_rotation_800x360', {
          keyShot: true,
          extraAssert: () => (dmStillVisible ? null : 'DM_THREAD_LOST_ON_ROTATION'),
        });
        await setViewport(page, 360, 800);
      } else {
        recordSkip('messages', 'dm_composer_ime', '360x390', 'DM input not visible');
      }
    });

    // ------------------------------------------------------------------
    // Suite 8: Settings sub-pages (ModelsSection, filtering rules, etc.) + LoginDialog
    // ------------------------------------------------------------------
    await runSuite('settings', async () => {
      await tapRootTab(page, 'mine');
      await wait(page, 500);
      await activeMain(page).locator('button:has-text("设置")').first().tap();
      await wait(page, 700);
      await audit(page, 'settings', 'settings_index_360x800');

      const sections = [
        { label: '账号管理', slug: 'accounts', checkLogin: true },
        { label: 'AI 助手与模型', slug: 'models', keyShot: true },
        { label: '外观与连接', slug: 'appearance' },
        { label: '消息提醒', slug: 'notifications' },
        { label: '逛吧过滤规则', slug: 'filters' },
        { label: '操作记录', slug: 'audit_logs' },
      ];

      for (const sec of sections) {
        const btn = activeMain(page).locator(`button:has-text("${sec.label}")`).first();
        if (!(await btn.isVisible().catch(() => false))) {
          recordSkip('settings', `set_${sec.slug}`, '360x800', `Settings entry "${sec.label}" not visible`);
          continue;
        }
        await btn.scrollIntoViewIfNeeded().catch(() => {});
        await btn.tap();
        await wait(page, 800);
        await audit(page, 'settings', `set_${sec.slug}_360x800`, { keyShot: Boolean(sec.keyShot) });

        const inp = activeMain(page)
          .locator('input[type="text"], input[type="url"], input[type="password"], input[type="number"], textarea')
          .first();
        if (await inp.isVisible().catch(() => false)) {
          await focusViaTap(page, inp);
          await setViewport(page, 360, 390);
          await audit(page, 'settings', `set_${sec.slug}_ime_360x390`, { expectFocus: true, keyShot: Boolean(sec.keyShot) });
          await setViewport(page, 360, 800);
          await page.evaluate(() => document.activeElement?.blur?.());
        }

        if (sec.checkLogin) {
          // QR login dialog
          const qrTrigger = activeMain(page)
            .locator('button:has-text("扫码登录"), button:has-text("添加账号"), button:has-text("登录")')
            .first();
          if (await qrTrigger.isVisible().catch(() => false)) {
            await qrTrigger.tap();
            await wait(page, 800);
            if (await page.locator('dialog[open]').isVisible().catch(() => false)) {
              await audit(page, 'settings', 'login_qr_360x800', { keyShot: true });
              await setViewport(page, 800, 360);
              await audit(page, 'settings', 'login_qr_landscape_800x360', {
                keyShot: true,
                extraAssert: (m) => (m.qrRect?.clippedBottom ? `QR_CLIPPED_BOTTOM(vis=${m.qrRect.visH}/${m.qrRect.rawH})` : null),
              });
              await setViewport(page, 360, 800);
              await dismissDialogs(page);
            }
          }

          // Manual cookie paste login dialog
          const pasteTrigger = activeMain(page).locator('button:has-text("粘贴凭据")').first();
          if (await pasteTrigger.isVisible().catch(() => false)) {
            await pasteTrigger.tap();
            await wait(page, 500);
            if (await page.locator('dialog[open]').isVisible().catch(() => false)) {
              await audit(page, 'settings', 'login_manual_360x800');
              const ci = page
                .locator('[data-testid="cookie-smart-input"], [data-testid="bduss-input"], dialog[open] textarea, dialog[open] input[type="password"]')
                .first();
              if (await ci.isVisible().catch(() => false)) {
                await focusViaTap(page, ci);
                await setViewport(page, 360, 390);
                await audit(page, 'settings', 'login_manual_ime_360x390', { expectFocus: true });
                await setViewport(page, 360, 340);
                await audit(page, 'settings', 'login_manual_ime_360x340', { expectFocus: true });
                await setViewport(page, 360, 800);
                await focusViaTap(page, ci);
                await setVisualViewportOnly(page, 390);
                await audit(page, 'settings', 'login_manual_ios_vv_390', { expectFocus: true, keyShot: true });
                await resetVisualViewportOnly(page);
              }
              await dismissDialogs(page);
            }
          }
        }

        // Return to Settings index
        const backAll = activeMain(page).locator('button:has-text("全部设置")').first();
        const sBack = page.locator('[data-testid="settings-mobile-back"]').first();
        if (await backAll.isVisible().catch(() => false)) {
          await backAll.tap();
          await wait(page, 400);
        } else if (await sBack.isVisible().catch(() => false)) {
          await sBack.tap();
          await wait(page, 400);
        } else {
          await goBackMobile(page);
          if (!(await activeMain(page).locator('button:has-text("外观与连接")').first().isVisible().catch(() => false))) {
            await tapRootTab(page, 'mine');
            await activeMain(page).locator('button:has-text("设置")').first().tap().catch(() => {});
            await wait(page, 500);
          }
        }
      }
    });

    // ------------------------------------------------------------------
    // Deep Usage-Scenario Matrix (--scenarios <csv>, default: all)
    // ------------------------------------------------------------------
    const requestedScenarios = new Set(opts.scenarios || []);
    const shouldRunScenario = (id) => requestedScenarios.has(id);
    let scenarioDiscoveredTid = null;
    let scenarioDiscoveredPid = null;

    const runScenario = async (id, fn) => {
      if (!shouldRunScenario(id)) return null;
      console.log(`\n=== Scenario: ${id} ===`);
      try {
        return await fn();
      } catch (err) {
        tracker.recordAssertion({
          scenario: id,
          id: 'scenario_exception',
          status: 'FAIL',
          source: 'real',
          detail: String(err?.stack || err).split('\n')[0].slice(0, 260),
        });
        return null;
      }
    };

    const unfollowedRes = await runScenario('unfollowed_forum_matrix', () =>
      runUnfollowedForumMatrix({
        page,
        apiBase,
        localToken,
        tracker,
        tapRootTab,
        activeMain,
        dismissDialogs,
      }),
    );
    if (unfollowedRes?.discoveredTid) scenarioDiscoveredTid = unfollowedRes.discoveredTid;
    if (unfollowedRes?.discoveredPid) scenarioDiscoveredPid = unfollowedRes.discoveredPid;

    const coldRestartRes = await runScenario('cold_restart_0ms_cache', () =>
      runColdRestartCache({
        browserContext: context,
        page,
        appOrigin,
        apiBase,
        tracker,
        tapRootTab,
        activeMain,
        dismissDialogs,
        blockedRequests,
        consoleErrors,
        pageErrors,
        apiErrors,
        setViewport,
      }),
    );
    if (coldRestartRes?.page) {
      page = coldRestartRes.page;
    }

    await runScenario('media_gestures_and_long_image', () =>
      runMediaGesturesAndLongImage({
        page,
        apiBase,
        localToken,
        tracker,
        tapRootTab,
        activeMain,
        dismissDialogs,
        setViewport,
      }),
    );

    await runScenario('deeplink_smart_paste_matrix', () =>
      runDeeplinkSmartPasteMatrix({
        page,
        apiBase,
        localToken,
        tracker,
        tapRootTab,
        dismissDialogs,
        discoveredTid: scenarioDiscoveredTid,
        discoveredPid: scenarioDiscoveredPid,
      }),
    );

    await runScenario('sign_bar_and_dossier', () =>
      runSignBarAndDossier({
        page,
        apiBase,
        localToken,
        tracker,
        tapRootTab,
        activeMain,
        dismissDialogs,
        closeDrawer,
      }),
    );

    const eventSnapshot = await page
      .evaluate(() => window.__tpEventTrace?.snapshot?.() ?? null)
      .catch(() => null);
    const astInventory = analyzeUiAstInventory(REPO_ROOT);
    const runtimeEventCoverage = summarizeRuntimeEventCoverage(astInventory.events, eventSnapshot);

    const manifestPath = path.join(shotDir, 'manifest.json');
    fs.writeFileSync(manifestPath, JSON.stringify(visionManifest, null, 2) + '\n', 'utf8');

    const astMdLines = [
      '# Real-Account Smoke — AST Screen & Runtime Event Coverage',
      '',
      `- Generated: ${new Date().toISOString()}`,
      `- Suites: ${(opts.only ? [...opts.only] : ALL_SUITES).join(', ')}`,
      `- Checks Executed: ${checks.length}`,
      `- Vision Manifest: \`${manifestPath}\` (${visionManifest.length} screenshots)`,
      '',
      renderAstAndEventCoverageMarkdown(astInventory, runtimeEventCoverage, checks.length),
      '',
    ];
    const astMdPath = path.join(outDir, 'REAL_SMOKE_AST_EVENT_COVERAGE.md');
    const astJsonPath = path.join(outDir, 'REAL_SMOKE_AST_EVENT_COVERAGE.json');
    fs.writeFileSync(astMdPath, astMdLines.join('\n'), 'utf8');
    fs.writeFileSync(
      astJsonPath,
      JSON.stringify(
        {
          generatedAt: new Date().toISOString(),
          checksCount: checks.length,
          visionManifestPath: manifestPath,
          visionManifestCount: visionManifest.length,
          astInventory,
          runtimeEventCoverage,
        },
        null,
        2,
      ) + '\n',
      'utf8',
    );

    const passed = checks.filter((c) => c.status === 'PASS').length;
    const failed = checks.filter((c) => c.status === 'FAIL').length;
    const skipped = checks.filter((c) => c.status === 'SKIP').length;
    const runtimeErrors = consoleErrors.length + pageErrors.length + apiErrors.length;
    const handlerErrors = runtimeEventCoverage.handlerErrors.length;

    const trackerSnapshot = tracker.snapshot();
    const { summaryJson, reportMarkdown } = buildAstDenominatorReport({
      astInventory,
      runtimeEventCoverage,
      trackerSnapshot,
      checks,
      runtimeCounts: {
        consoleErrors: consoleErrors.length,
        pageErrors: pageErrors.length,
        handlerErrors,
        blockedRequests: blockedRequests.length,
      },
      meta: {
        scenarios: opts.scenarios,
        suites: opts.only ? [...opts.only] : ALL_SUITES,
        shots: opts.shots,
        theme: opts.theme,
        testGuardActive: true,
        dbKind: health.db_kind,
        fixtureMode: health.fixture_mode,
      },
    });
    const summaryJsonPath = path.join(outDir, 'summary.json');
    const scenarioAstMdPath = path.join(outDir, 'scenario-ast-report.md');
    fs.writeFileSync(summaryJsonPath, JSON.stringify(summaryJson, null, 2), 'utf8');
    fs.writeFileSync(scenarioAstMdPath, reportMarkdown, 'utf8');
    const scenarioFailCount = summaryJson.scenarioAssertions.fail;

    const report = {
      timestamp: new Date().toISOString(),
      config: {
        binary: binPath,
        webDist: webDistDir,
        dataDirSource: srcDataDir,
        outDir,
        apiPort,
        webPort,
        suites: opts.only ? [...opts.only] : ALL_SUITES,
        scenarios: opts.scenarios,
        shots: opts.shots,
        checkTouchTargets: opts.checkTouchTargets,
        testGuardActive: true,
        dbKind: health.db_kind,
        fixtureMode: health.fixture_mode,
      },
      summary: {
        total: checks.length,
        passed,
        failed,
        skipped,
        blockedRequests: blockedRequests.length,
        consoleErrors: consoleErrors.length,
        pageErrors: pageErrors.length,
        apiErrors: apiErrors.length,
        handlerErrors,
        realEventTypesFired: runtimeEventCoverage.firedEventTypesCount,
        realEventTypesTotal: runtimeEventCoverage.distinctAstEventTypes,
        visionManifestCount: visionManifest.length,
        scenarioAssertions: summaryJson.scenarioAssertions,
        skeletonFlashCount: summaryJson.reliability.skeletonFlashCount,
        forumsCountDelta: summaryJson.reliability.forumsCountDelta,
        astExercisedControls: summaryJson.astDenominator.exercisedControlsCount,
        astTotalControls: summaryJson.astDenominator.totalAstControls,
        astExercisedControlPct: summaryJson.astDenominator.exercisedControlPct,
      },
      astCoverageReport: astMdPath,
      astCoverageJson: astJsonPath,
      summaryJsonPath,
      scenarioAstReportPath: scenarioAstMdPath,
      visionManifestPath: manifestPath,
      blockedRequests,
      consoleErrors,
      pageErrors,
      apiErrors,
      handlerErrors: runtimeEventCoverage.handlerErrors,
      checks,
      scenarios: summaryJson.scenarios,
      scenarioAssertions: summaryJson.assertions,
    };

    const reportPath = path.join(outDir, 'report.json');
    fs.writeFileSync(reportPath, JSON.stringify(report, null, 2));

    console.log('\n' + formatTable(checks));
    console.log(`\nSummary: ${passed} PASS, ${failed} FAIL, ${skipped} SKIP (${checks.length} total)`);
    console.log(`Scenarios: ${summaryJson.scenarioAssertions.pass} PASS, ${scenarioFailCount} FAIL, ${summaryJson.scenarioAssertions.skip} SKIP (${summaryJson.scenarioAssertions.real} real, ${summaryJson.scenarioAssertions.synthetic_probe} synthetic_probe)`);
    console.log(`Guard: blocked ${blockedRequests.length} mutating request(s) | consoleErr=${consoleErrors.length} pageErr=${pageErrors.length} apiErr=${apiErrors.length}`);
    console.log(`AST Denominator: ${summaryJson.astDenominator.exercisedControlsCount}/${summaryJson.astDenominator.totalAstControls} controls (${summaryJson.astDenominator.exercisedControlPct}%) | ${checks.length}/${astInventory.screens.tier2BaseScreens} base | Real Events Fired: ${runtimeEventCoverage.firedEventTypesCount}/${runtimeEventCoverage.distinctAstEventTypes} (${runtimeEventCoverage.typeCoveragePct}%) | Handler Errors: ${handlerErrors}`);
    console.log(`SkeletonFlashes: ${summaryJson.reliability.skeletonFlashCount} | forumsCountDelta: ${summaryJson.reliability.forumsCountDelta === null ? 'N/A' : summaryJson.reliability.forumsCountDelta}`);
    console.log(`Vision Manifest: ${manifestPath} (${visionManifest.length} screenshots) | AST Report: ${astMdPath}`);
    console.log(`Scenario Summary JSON: ${summaryJsonPath} | Scenario AST Report: ${scenarioAstMdPath}`);
    console.log(`Report: ${reportPath}`);
    if (opts.keepTmp) console.log(`Temp data dir kept: ${tmpDataDir}`);
    if (consoleErrors.length) console.log('Console errors:', consoleErrors);
    if (pageErrors.length) console.log('Page errors:', pageErrors);
    if (apiErrors.length) console.log('API errors:', apiErrors);
    if (handlerErrors > 0) console.log('DOM event handler errors:', runtimeEventCoverage.handlerErrors);

    if (failed > 0 || scenarioFailCount > 0 || runtimeErrors > 0 || handlerErrors > 0) {
      process.exitCode = 1;
    }
  } finally {
    process.removeListener('SIGINT', onSignal);
    process.removeListener('SIGTERM', onSignal);
    await cleanup();
    console.log('Cleanup complete: browser, static server, guarded API server, and temp data copy stopped/removed.');
  }
}

main().catch((e) => {
  console.error('FATAL:', e);
  process.exit(1);
});
