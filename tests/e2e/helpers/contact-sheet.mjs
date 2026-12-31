#!/usr/bin/env node
/**
 * 截图矩阵接触表拼图生成器
 * 自动优先使用 `chromium_headless_shell-*`，输出清晰带标签的网格 PNG：
 * - contact-sheet-login.png         (L01–L08)
 * - contact-sheet-desktop-light.png (D* light)
 * - contact-sheet-desktop-dark.png  (D* dark)
 * - contact-sheet-mobile-light.png  (M* light)
 * - contact-sheet-mobile-dark.png   (M* dark)
 * - contact-sheet-compact.png       (C*)
 */
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { chromium } from '@playwright/test';

const ROOT = path.resolve(import.meta.dirname, '..');
const SHOTS_DIR = path.join(ROOT, 'artifacts', 'screenshots');
const LOGIN_DIR = path.join(ROOT, 'artifacts', 'login');
const OUT_DIR = path.join(ROOT, 'artifacts');

function findLocalChromium() {
  const cacheDir = path.join(os.homedir(), '.cache', 'ms-playwright');
  if (!fs.existsSync(cacheDir)) return undefined;

  const entries = fs.readdirSync(cacheDir).sort().reverse();
  const headlessDirs = entries.filter((d) => d.startsWith('chromium_headless_shell-'));
  for (const dir of headlessDirs) {
    const candidates = [
      path.join(cacheDir, dir, 'chrome-linux', 'headless_shell'),
      path.join(cacheDir, dir, 'chrome-headless-shell-linux64', 'chrome-headless-shell'),
    ];
    for (const candidate of candidates) {
      if (fs.existsSync(candidate)) return candidate;
    }
  }

  const fullDirs = entries.filter((d) => d.startsWith('chromium-'));
  for (const dir of fullDirs) {
    const candidates = [
      path.join(cacheDir, dir, 'chrome-linux', 'chrome'),
      path.join(cacheDir, dir, 'chrome-linux64', 'chrome'),
    ];
    for (const candidate of candidates) {
      if (fs.existsSync(candidate)) return candidate;
    }
  }

  return undefined;
}

function escapeHtml(text) {
  return text
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;');
}

async function buildSheet({ name, sourceDirs, cols, tileWidth, themeLabel, onlyFiles }) {
  const picked = [];
  const seen = new Set();
  const allow = onlyFiles ? new Set(onlyFiles) : null;
  for (const dir of sourceDirs) {
    if (!fs.existsSync(dir)) continue;
    for (const file of fs.readdirSync(dir).filter((f) => f.endsWith('.png')).sort()) {
      if (seen.has(file)) continue;
      if (allow && !allow.has(file)) continue;
      seen.add(file);
      picked.push({ file, fullPath: path.join(dir, file) });
    }
  }
  if (onlyFiles) {
    const order = new Map(onlyFiles.map((f, i) => [f, i]));
    picked.sort((a, b) => (order.get(a.file) ?? 999) - (order.get(b.file) ?? 999));
  } else {
    picked.sort((a, b) => a.file.localeCompare(b.file));
  }
  if (picked.length === 0) {
    console.log(`[contact-sheet] skipped ${name} (no PNG files found)`);
    return null;
  }

  const cards = picked.map(({ file, fullPath }) => {
    const dataUri = `data:image/png;base64,${fs.readFileSync(fullPath).toString('base64')}`;
    const title = escapeHtml(file.replace(/\.png$/, ''));
    return `<div class="card"><div class="label">${title}</div><img src="${dataUri}" /></div>`;
  });

  const html = `<!doctype html>
<html>
<head>
<meta charset="utf-8" />
<style>
  * { box-sizing: border-box; }
  body { margin: 0; padding: 24px; background: #0f172a; color: #f8fafc; font-family: system-ui, -apple-system, 'Noto Sans SC', sans-serif; }
  header { display: flex; align-items: baseline; justify-content: space-between; margin: 0 0 18px; }
  h1 { margin: 0; font-size: 20px; font-weight: 600; }
  .meta { font-size: 13px; color: #94a3b8; }
  .grid { display: grid; grid-template-columns: repeat(${cols}, ${tileWidth}px); gap: 16px; align-items: start; }
  .card { background: #1e293b; border: 1px solid #334155; border-radius: 10px; overflow: hidden; }
  .label { padding: 8px 12px; font-size: 12px; font-weight: 600; color: #e2e8f0; border-bottom: 1px solid #334155; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  img { display: block; width: 100%; height: auto; background: #020617; }
</style>
</head>
<body>
  <header>
    <h1>Tieba Prime Visual Matrix — ${escapeHtml(themeLabel)}</h1>
    <span class="meta">${picked.length} states</span>
  </header>
  <div class="grid">${cards.join('\n')}</div>
</body>
</html>`;

  const executablePath = process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE_PATH?.trim() || findLocalChromium();
  const browser = await chromium.launch({
    ...(executablePath ? { executablePath } : {}),
    args: ['--no-sandbox', '--disable-dev-shm-usage', '--disable-gpu-sandbox'],
  });
  try {
    const page = await browser.newPage({
      viewport: { width: cols * tileWidth + (cols - 1) * 16 + 48, height: 1200 },
    });
    await page.setContent(html, { waitUntil: 'load' });
    const outFile = path.join(OUT_DIR, `contact-sheet-${name}.png`);
    fs.mkdirSync(OUT_DIR, { recursive: true });
    await page.screenshot({ path: outFile, fullPage: true });
    console.log(`[contact-sheet] wrote ${outFile} (${picked.length} tiles)`);
    return outFile;
  } finally {
    await browser.close();
  }
}

const GROUPS = [
  {
    name: 'login',
    themeLabel: 'Login Journey (L01–L08)',
    sourceDirs: [LOGIN_DIR, path.join(SHOTS_DIR, 'login')],
    cols: 3,
    tileWidth: 560,
  },
  {
    name: 'desktop-light',
    themeLabel: 'Desktop 1440×900 — Light (D*)',
    sourceDirs: [path.join(SHOTS_DIR, 'desktop-light')],
    cols: 3,
    tileWidth: 560,
  },
  {
    name: 'desktop-dark',
    themeLabel: 'Desktop 1440×900 — Dark (D*)',
    sourceDirs: [path.join(SHOTS_DIR, 'desktop-dark')],
    cols: 3,
    tileWidth: 560,
  },
  {
    name: 'mobile-light',
    themeLabel: 'Mobile 390×844 — Light (M*)',
    sourceDirs: [path.join(SHOTS_DIR, 'mobile-light')],
    cols: 4,
    tileWidth: 320,
  },
  {
    name: 'mobile-dark',
    themeLabel: 'Mobile 390×844 — Dark (M*)',
    sourceDirs: [path.join(SHOTS_DIR, 'mobile-dark')],
    cols: 4,
    tileWidth: 320,
  },
  {
    name: 'compact',
    themeLabel: 'Compact 1024×768 (C*)',
    sourceDirs: [path.join(SHOTS_DIR, 'compact')],
    cols: 2,
    tileWidth: 680,
  },
  {
    name: 'round3',
    themeLabel: 'Round 3 Feature Showcase (Messages · Inspect · Templates · Dry-Run · Cleaners)',
    sourceDirs: [
      path.join(SHOTS_DIR, 'desktop-light'),
      path.join(SHOTS_DIR, 'mobile-light'),
      path.join(SHOTS_DIR, 'round3'),
    ],
    onlyFiles: [
      'D21-messages-replies.png',
      'D21b-messages-dm.png',
      'M14-messages-mobile.png',
      'R3-01-inspect-modal.png',
      'R3-02-templates-modal.png',
      'R3-03-dryrun-confirm.png',
      'R3-04-cleaners-grouped.png',
    ],
    cols: 3,
    tileWidth: 560,
  },
  {
    name: 'round4',
    themeLabel: 'Round 4 Tieba Native Layout (0px Sidebar / Q2 Replay / Mobile)',
    sourceDirs: [path.join(SHOTS_DIR, 'round4')],
    cols: 3,
    tileWidth: 560,
    mirrorTo: path.join(SHOTS_DIR, 'contact-sheet-round4.png'),
  },
];

const SHEETS_DOCS_DIR = path.resolve(ROOT, '../../docs/qa/screenshots/sheets');
fs.mkdirSync(SHEETS_DOCS_DIR, { recursive: true });

for (const group of GROUPS) {
  await buildSheet(group);
  const out = path.join(OUT_DIR, `contact-sheet-${group.name}.png`);
  if (fs.existsSync(out)) {
    const docsTarget = path.join(SHEETS_DOCS_DIR, `contact-sheet-${group.name}.png`);
    fs.copyFileSync(out, docsTarget);
    console.log(`[contact-sheet] mirrored docs/qa/screenshots/sheets/contact-sheet-${group.name}.png`);
    if (group.mirrorTo) {
      fs.copyFileSync(out, group.mirrorTo);
      console.log(`[contact-sheet] mirrored ${path.relative(ROOT, group.mirrorTo)}`);
    }
  }
}
