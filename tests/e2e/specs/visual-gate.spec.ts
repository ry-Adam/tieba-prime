import { expect, test, type Browser, type BrowserContext, type Locator, type Page } from '@playwright/test';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import zlib from 'node:zlib';
import {
  FIXTURE_FORUM_NAME,
  SELECTORS,
  acceptDisclaimer,
  applyThemePreference,
  navigateToPage,
  startFreshServer,
  waitForAppReady,
  waitForServerHealth,
  type FreshServerHandle,
} from '../helpers/app';
import { attachHealthTracker, waitForHomeDigestSettled } from '../helpers/dom-health';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const OUT_DIR = path.resolve(__dirname, '../test-results/visual-gate');
const ASSISTANT_SCOPE = '__assistant__';

function getAssistantDrawer(page: Page): Locator {
  return page
    .locator('aside, [role="complementary"], dialog')
    .filter({ has: page.getByRole('heading', { name: '助手', exact: true }) })
    .first();
}

async function openForumClean(page: Page, forumName = FIXTURE_FORUM_NAME): Promise<Locator> {
  const forumTitle = forumName.endsWith('吧') ? forumName : `${forumName}吧`;
  const vp = page.viewportSize()!;
  if (vp.width < 768) {
    const forumsNav = page.getByTestId('nav-item-forums').first();
    if (await forumsNav.isVisible().catch(() => false)) {
      await forumsNav.click();
      await page.waitForTimeout(150);
    }
  } else {
    const forumsTab = page.getByTestId('home-tab-forums').first();
    if (await forumsTab.isVisible().catch(() => false)) {
      await forumsTab.click();
      await page.waitForTimeout(150);
    }
  }
  const forumBtn = page
    .locator('main:not(.hidden)')
    .getByRole('button', { name: new RegExp(forumName) })
    .first();
  if (!(await forumBtn.isVisible().catch(() => false))) {
    const homeForumsTab = page.getByTestId('home-tab-forums').first();
    if (await homeForumsTab.isVisible().catch(() => false)) {
      await homeForumsTab.click();
    }
  }
  await expect(forumBtn).toBeVisible({ timeout: 8_000 });
  await forumBtn.click();
  const forumMain = page.locator(`main[aria-label="${forumTitle}"]`);
  await expect(forumMain).toBeVisible({ timeout: 8_000 });
  await expect(forumMain.locator('article').first()).toBeVisible({ timeout: 8_000 });
  return forumMain;
}

async function openThreadFromForum(page: Page, forumMain: Locator): Promise<Locator> {
  const target = forumMain.locator('article h3 [role="button"]').filter({ hasText: '雨后的老街' });
  const chosen = (await target.count()) > 0
    ? target.first()
    : forumMain.locator('article h3 [role="button"]').first();
  await expect(chosen).toBeVisible({ timeout: 8_000 });
  await chosen.click();
  const threadMain = page.locator('main').filter({ has: page.locator('article[data-pid]') }).first();
  await expect(threadMain).toBeVisible({ timeout: 8_000 });
  await expect(threadMain.locator('img').first()).toBeVisible({ timeout: 8_000 });
  return threadMain;
}

async function openAssistantDrawer(page: Page): Promise<Locator> {
  const drawer = getAssistantDrawer(page);
  if (await drawer.isVisible().catch(() => false)) {
    return drawer;
  }
  const mobileBtn = page.getByRole('button', { name: '打开助手' });
  if (await mobileBtn.isVisible().catch(() => false)) {
    await mobileBtn.click();
  } else {
    const topBtn = page.getByRole('button', { name: 'AI 助手', exact: true });
    if (await topBtn.isVisible().catch(() => false)) {
      await topBtn.click();
    } else {
      await page.keyboard.press('Control+j');
    }
  }
  await expect(drawer).toBeVisible({ timeout: 8_000 });
  return drawer;
}

async function closeAssistantDrawer(page: Page): Promise<void> {
  const drawer = getAssistantDrawer(page);
  if (!(await drawer.isVisible().catch(() => false))) return;
  const closeBtn = drawer.getByRole('button', { name: /^关闭(助手)?$/ }).first();
  if (await closeBtn.isVisible().catch(() => false)) {
    await closeBtn.click();
  } else {
    await page.keyboard.press('Escape');
  }
  await expect(drawer).toBeHidden({ timeout: 5_000 });
}

type VisualRouteKey = 'home' | 'forum' | 'thread' | 'patrol' | 'assistant' | 'settings';

interface PngPixelMetrics {
  width: number;
  height: number;
  colorType: number;
  meanLuminance: number;
  luminanceStdDev: number;
  meanChannelVariance: number;
  distinctColors: number;
  nonExtremeRatio: number;
  sampledPixels: number;
}

interface ImageAuditResult {
  totalVisible: number;
  broken: Array<{ src: string; alt: string; complete: boolean; naturalWidth: number; naturalHeight: number }>;
  loadedDimensions: Array<{ alt: string; naturalWidth: number; naturalHeight: number }>;
}

interface LayoutAuditResult {
  innerWidth: number;
  innerHeight: number;
  scrollWidth: number;
  overflowPx: number;
  visibleControls: number;
  invalidControls: Array<{ text: string; tag: string; left: number; right: number; width: number; height: number }>;
}

interface RouteGateRecord {
  profile: string;
  route: VisualRouteKey;
  viewport: { width: number; height: number };
  theme: 'light' | 'dark';
  screenshot: string;
  pixels: PngPixelMetrics;
  images: ImageAuditResult;
  layout: LayoutAuditResult;
  imeReachability?: {
    target: string;
    inputBox: { x: number; y: number; width: number; height: number };
    ctaBox: { x: number; y: number; width: number; height: number };
  };
}

// ---------------------------------------------------------------------------
// Pure-Node PNG encoder & decoder (zero external npm dependencies)
// ---------------------------------------------------------------------------

const PNG_SIGNATURE = Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]);

const CRC32_TABLE = (() => {
  const table = new Uint32Array(256);
  for (let i = 0; i < 256; i++) {
    let c = i;
    for (let k = 0; k < 8; k++) {
      c = (c & 1) !== 0 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    }
    table[i] = c >>> 0;
  }
  return table;
})();

function crc32(buf: Buffer): number {
  let c = 0xffffffff;
  for (let i = 0; i < buf.length; i++) {
    c = CRC32_TABLE[(c ^ buf[i]) & 0xff] ^ (c >>> 8);
  }
  return (c ^ 0xffffffff) >>> 0;
}

function pngChunk(type: string, data: Buffer): Buffer {
  const typeBuf = Buffer.from(type, 'ascii');
  const lenBuf = Buffer.alloc(4);
  lenBuf.writeUInt32BE(data.length, 0);
  const crcInput = Buffer.concat([typeBuf, data]);
  const crcBuf = Buffer.alloc(4);
  crcBuf.writeUInt32BE(crc32(crcInput), 0);
  return Buffer.concat([lenBuf, typeBuf, data, crcBuf]);
}

/** Generate a deterministic valid RGB PNG with a 2x2 color gradient pattern. */
function makeSyntheticPng(width: number, height: number): Buffer {
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0);
  ihdr.writeUInt32BE(height, 4);
  ihdr[8] = 8; // bit depth
  ihdr[9] = 2; // RGB
  ihdr[10] = 0;
  ihdr[11] = 0;
  ihdr[12] = 0;

  const rowStride = 1 + width * 3;
  const raw = Buffer.alloc(rowStride * height);
  for (let y = 0; y < height; y++) {
    const rowStart = y * rowStride;
    raw[rowStart] = 0; // filter None
    for (let x = 0; x < width; x++) {
      const idx = rowStart + 1 + x * 3;
      raw[idx] = Math.round((x / Math.max(1, width - 1)) * 220) + 20;
      raw[idx + 1] = Math.round((y / Math.max(1, height - 1)) * 180) + 40;
      raw[idx + 2] = ((x >> 2) + (y >> 2)) % 2 === 0 ? 210 : 75;
    }
  }
  const idat = zlib.deflateSync(raw);
  return Buffer.concat([
    PNG_SIGNATURE,
    pngChunk('IHDR', ihdr),
    pngChunk('IDAT', idat),
    pngChunk('IEND', Buffer.alloc(0)),
  ]);
}

function paethPredictor(a: number, b: number, c: number): number {
  const p = a + b - c;
  const pa = Math.abs(p - a);
  const pb = Math.abs(p - b);
  const pc = Math.abs(p - c);
  if (pa <= pb && pa <= pc) return a;
  if (pb <= pc) return b;
  return c;
}

/**
 * Decode a non-interlaced 8-bit PNG screenshot buffer directly in Node using `node:zlib`
 * and compute luminance, standard deviation, RGB channel variance, and color diversity.
 */
function decodePngMetrics(png: Buffer): PngPixelMetrics {
  if (png.length < 8 || !png.subarray(0, 8).equals(PNG_SIGNATURE)) {
    throw new Error('Invalid PNG signature in screenshot buffer');
  }

  let offset = 8;
  let width = 0;
  let height = 0;
  let bitDepth = 0;
  let colorType = 0;
  let interlace = 0;
  const idatParts: Buffer[] = [];

  while (offset + 8 <= png.length) {
    const length = png.readUInt32BE(offset);
    const type = png.subarray(offset + 4, offset + 8).toString('ascii');
    const dataStart = offset + 8;
    const dataEnd = dataStart + length;
    if (dataEnd + 4 > png.length) {
      throw new Error(`Truncated PNG chunk "${type}"`);
    }
    const data = png.subarray(dataStart, dataEnd);
    if (type === 'IHDR') {
      width = data.readUInt32BE(0);
      height = data.readUInt32BE(4);
      bitDepth = data[8];
      colorType = data[9];
      interlace = data[12];
    } else if (type === 'IDAT') {
      idatParts.push(data);
    } else if (type === 'IEND') {
      break;
    }
    offset = dataEnd + 4;
  }

  if (width === 0 || height === 0) {
    throw new Error('PNG missing valid IHDR dimensions');
  }
  if (bitDepth !== 8 || interlace !== 0) {
    throw new Error(`Unsupported PNG format (bitDepth=${bitDepth}, interlace=${interlace})`);
  }

  let bpp = 0;
  switch (colorType) {
    case 0:
      bpp = 1; // Grayscale
      break;
    case 2:
      bpp = 3; // RGB
      break;
    case 4:
      bpp = 2; // Grayscale + Alpha
      break;
    case 6:
      bpp = 4; // RGBA
      break;
    default:
      throw new Error(`Unsupported PNG colorType=${colorType}`);
  }

  const stride = width * bpp;
  const inflated = zlib.inflateSync(Buffer.concat(idatParts));
  const expected = height * (1 + stride);
  if (inflated.length < expected) {
    throw new Error(`Inflated PNG buffer too short: got ${inflated.length}, expected ${expected}`);
  }

  const prevRow = new Uint8Array(stride);
  const currRow = new Uint8Array(stride);

  // Sample deterministically across the image so desktop 1440x900 frames stay super fast.
  const stepX = Math.max(1, Math.floor(width / 180));
  const stepY = Math.max(1, Math.floor(height / 180));

  let sampledPixels = 0;
  let sumLum = 0;
  let sumLumSq = 0;
  let sumR = 0;
  let sumG = 0;
  let sumB = 0;
  let sumRSq = 0;
  let sumGSq = 0;
  let sumBSq = 0;
  let nonExtreme = 0;
  const distinctSet = new Set<number>();

  for (let y = 0; y < height; y++) {
    const rowOffset = y * (1 + stride);
    const filter = inflated[rowOffset];
    for (let i = 0; i < stride; i++) {
      const rawByte = inflated[rowOffset + 1 + i];
      const left = i >= bpp ? currRow[i - bpp] : 0;
      const up = prevRow[i];
      const upLeft = i >= bpp ? prevRow[i - bpp] : 0;
      let val = rawByte;
      if (filter === 1) val = (rawByte + left) & 0xff;
      else if (filter === 2) val = (rawByte + up) & 0xff;
      else if (filter === 3) val = (rawByte + ((left + up) >> 1)) & 0xff;
      else if (filter === 4) val = (rawByte + paethPredictor(left, up, upLeft)) & 0xff;
      else if (filter !== 0) throw new Error(`Unsupported PNG scanline filter=${filter}`);
      currRow[i] = val;
    }

    if (y % stepY === 0) {
      for (let x = 0; x < width; x += stepX) {
        const px = x * bpp;
        let r = 0;
        let g = 0;
        let b = 0;
        if (colorType === 0 || colorType === 4) {
          r = currRow[px];
          g = currRow[px];
          b = currRow[px];
        } else {
          r = currRow[px];
          g = currRow[px + 1];
          b = currRow[px + 2];
        }
        const lum = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        sumLum += lum;
        sumLumSq += lum * lum;
        sumR += r;
        sumG += g;
        sumB += b;
        sumRSq += r * r;
        sumGSq += g * g;
        sumBSq += b * b;
        if (!((r >= 253 && g >= 253 && b >= 253) || (r <= 2 && g <= 2 && b <= 2))) {
          nonExtreme += 1;
        }
        distinctSet.add(((r >> 4) << 8) | ((g >> 4) << 4) | (b >> 4));
        sampledPixels += 1;
      }
    }
    prevRow.set(currRow);
  }

  const n = Math.max(1, sampledPixels);
  const meanLum = sumLum / n;
  const varLum = Math.max(0, sumLumSq / n - meanLum * meanLum);
  const meanR = sumR / n;
  const meanG = sumG / n;
  const meanB = sumB / n;
  const varR = Math.max(0, sumRSq / n - meanR * meanR);
  const varG = Math.max(0, sumGSq / n - meanG * meanG);
  const varB = Math.max(0, sumBSq / n - meanB * meanB);

  return {
    width,
    height,
    colorType,
    meanLuminance: Number(meanLum.toFixed(2)),
    luminanceStdDev: Number(Math.sqrt(varLum).toFixed(2)),
    meanChannelVariance: Number(((varR + varG + varB) / 3).toFixed(2)),
    distinctColors: distinctSet.size,
    nonExtremeRatio: Number((nonExtreme / n).toFixed(4)),
    sampledPixels,
  };
}

// ---------------------------------------------------------------------------
// Mock vision provider & SSE stream for Assistant Drawer multimodal test
// ---------------------------------------------------------------------------

async function mockVisionAssistantRoutes(page: Page): Promise<void> {
  await page.route('**/api/models/providers', async (route) => {
    if (route.request().method() !== 'GET') return route.fallback();
    await route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify({
        ok: true,
        data: [
          {
            id: 'vg-mock-vision',
            name: '视觉回归测试模型',
            protocol: 'open_ai_compat',
            base_url: 'http://127.0.0.1:11434/v1',
            model_name: 'mock-vision-model',
            has_api_key: false,
            api_key_masked: '',
            extra_headers: {},
            supports_vision: true,
            max_tokens: 1024,
            temperature: 0.1,
            timeout_secs: 30,
            enabled: true,
            updated_at: new Date().toISOString(),
          },
        ],
      }),
    });
  });
  await page.route('**/api/assistant/chat/stream', async (route) => {
    const body = [
      `event: content_delta\ndata: ${JSON.stringify({ type: 'content_delta', delta: '已收到图片并完成视觉内容核查，画面正常。' })}\n\n`,
      `event: done\ndata: ${JSON.stringify({ type: 'done', session_id: 'visual-gate-session' })}\n\n`,
    ].join('');
    await route.fulfill({
      status: 200,
      contentType: 'text/event-stream; charset=utf-8',
      body,
    });
  });
}

// ---------------------------------------------------------------------------
// Automated DOM, Image, Pixel & IME Reachability Gates
// ---------------------------------------------------------------------------

async function settleVisualFrame(page: Page): Promise<void> {
  await page.evaluate(async () => {
    if (document.fonts && document.fonts.ready) {
      await document.fonts.ready;
    }
    const imgs = Array.from(document.querySelectorAll('img'));
    await Promise.all(
      imgs.map(
        (img) =>
          img.complete
            ? Promise.resolve()
            : new Promise<void>((resolve) => {
                const timer = setTimeout(resolve, 2500);
                img.addEventListener('load', () => {
                  clearTimeout(timer);
                  resolve();
                }, { once: true });
                img.addEventListener('error', () => {
                  clearTimeout(timer);
                  resolve();
                }, { once: true });
              }),
      ),
    );
  });
  await page.evaluate(
    () => new Promise<void>((r) => requestAnimationFrame(() => requestAnimationFrame(() => r()))),
  );
  await page.waitForTimeout(180);
}

async function auditVisibleImages(page: Page): Promise<ImageAuditResult> {
  return page.evaluate(() => {
    const imgs = Array.from(document.querySelectorAll('img'));
    const broken: Array<{ src: string; alt: string; complete: boolean; naturalWidth: number; naturalHeight: number }> = [];
    const loadedDimensions: Array<{ alt: string; naturalWidth: number; naturalHeight: number }> = [];
    let totalVisible = 0;

    for (const img of imgs) {
      const style = window.getComputedStyle(img);
      if (style.display === 'none' || style.visibility === 'hidden' || Number(style.opacity) === 0) {
        continue;
      }
      const rect = img.getBoundingClientRect();
      if (rect.width < 1 || rect.height < 1) continue;
      // Ignore images clipped entirely inside a collapsed/hidden container.
      if (img.closest('.hidden, [hidden]')) continue;
      totalVisible += 1;
      if (!img.complete || img.naturalWidth <= 0 || img.naturalHeight <= 0) {
        broken.push({
          src: (img.currentSrc || img.getAttribute('src') || '').slice(0, 120),
          alt: img.alt || '',
          complete: img.complete,
          naturalWidth: img.naturalWidth,
          naturalHeight: img.naturalHeight,
        });
      } else {
        loadedDimensions.push({
          alt: (img.alt || '').slice(0, 40),
          naturalWidth: img.naturalWidth,
          naturalHeight: img.naturalHeight,
        });
      }
    }
    return { totalVisible, broken, loadedDimensions };
  });
}

async function auditLayoutAndControls(page: Page, scopeSelector?: string): Promise<LayoutAuditResult> {
  return page.evaluate((selector) => {
    const innerWidth = window.innerWidth;
    const innerHeight = window.innerHeight;
    const scrollWidth = document.documentElement.scrollWidth;
    const overflowPx = Math.max(0, scrollWidth - innerWidth);

    const visibleMain = Array.from(document.querySelectorAll('main')).find((m) => {
      const s = window.getComputedStyle(m);
      const r = m.getBoundingClientRect();
      return s.display !== 'none' && s.visibility !== 'hidden' && r.width > 10 && r.height > 10;
    });

    const root =
      selector === '__assistant__'
        ? Array.from(document.querySelectorAll('aside, [role="complementary"], dialog')).find(
            (el) => el.querySelector('h2')?.textContent?.trim() === '助手',
          ) ?? document.body
        : (selector ? document.querySelector(selector) : null)
          ?? visibleMain
          ?? document.body;

    const candidates = Array.from(
      root.querySelectorAll('button, a[href], input:not([type="hidden"]), textarea, select, [role="tab"]'),
    ) as HTMLElement[];

    let visibleControls = 0;
    const invalidControls: Array<{ text: string; tag: string; left: number; right: number; width: number; height: number }> = [];

    for (const el of candidates) {
      if (el.closest('.hidden, [hidden], [aria-hidden="true"]')) continue;
      const style = window.getComputedStyle(el);
      if (style.display === 'none' || style.visibility === 'hidden' || Number(style.opacity) === 0) continue;
      // Skip accessible sr-only visually hidden inputs (e.g. 1x1 file upload input).
      if (el.classList.contains('sr-only') || style.clipPath === 'inset(50%)') continue;
      const rect = el.getBoundingClientRect();
      if (rect.width === 0 && rect.height === 0) continue;
      if (el.tagName === 'INPUT' && (el as HTMLInputElement).type === 'file' && rect.width <= 2 && rect.height <= 2) {
        continue;
      }

      // Skip controls completely scrolled out vertically.
      if (rect.bottom < 0 || rect.top > innerHeight) continue;

      // Skip horizontally scrollable carousel/tab-strip children inside overflow-x containers.
      let insideHorizontalScroller = false;
      let parent = el.parentElement;
      while (parent && parent !== document.body) {
        const ps = window.getComputedStyle(parent);
        if ((ps.overflowX === 'auto' || ps.overflowX === 'scroll') && parent.scrollWidth > parent.clientWidth + 1) {
          insideHorizontalScroller = true;
          break;
        }
        parent = parent.parentElement;
      }

      visibleControls += 1;
      const minSizeOk = rect.width >= 8 && rect.height >= 8;
      const inHorizViewport = insideHorizontalScroller || (rect.left >= -2 && rect.right <= innerWidth + 2);
      if (!minSizeOk || !inHorizViewport) {
        invalidControls.push({
          text: (el.getAttribute('aria-label') || el.textContent || '').trim().slice(0, 32),
          tag: el.tagName.toLowerCase(),
          left: Math.round(rect.left),
          right: Math.round(rect.right),
          width: Math.round(rect.width),
          height: Math.round(rect.height),
        });
      }
    }

    return {
      innerWidth,
      innerHeight,
      scrollWidth,
      overflowPx,
      visibleControls,
      invalidControls: invalidControls.slice(0, 12),
    };
  }, scopeSelector ?? null);
}

async function captureAndVerifyRoute(
  page: Page,
  profile: string,
  route: VisualRouteKey,
  theme: 'light' | 'dark',
  options: {
    requireImages?: boolean;
    scopeSelector?: string;
    records: RouteGateRecord[];
  },
): Promise<RouteGateRecord> {
  await settleVisualFrame(page);
  const label = `${profile}/${route}`;
  const vp = page.viewportSize()!;
  const fileName = `${profile}-${route}.png`;
  const filePath = path.join(OUT_DIR, fileName);
  const pngBuffer = await page.screenshot({ path: filePath, fullPage: false, animations: 'disabled' });

  const pixels = decodePngMetrics(pngBuffer);
  // Real PNG pixel sanity gates: never blank, solid white, or solid black frame.
  expect(pixels.width, `[${label}] PNG width must match viewport`).toBeGreaterThanOrEqual(vp.width);
  expect(pixels.height, `[${label}] PNG height must match viewport`).toBeGreaterThanOrEqual(vp.height);
  expect(
    pixels.meanChannelVariance,
    `[${label}] blank/flat screen detected (meanChannelVariance=${pixels.meanChannelVariance})`,
  ).toBeGreaterThan(25);
  expect(
    pixels.luminanceStdDev,
    `[${label}] insufficient luminance contrast (luminanceStdDev=${pixels.luminanceStdDev})`,
  ).toBeGreaterThan(5);
  expect(
    pixels.distinctColors,
    `[${label}] too few distinct quantized colors (${pixels.distinctColors})`,
  ).toBeGreaterThanOrEqual(4);
  expect(
    pixels.nonExtremeRatio,
    `[${label}] almost all pixels are pure black/white (${pixels.nonExtremeRatio})`,
  ).toBeGreaterThan(0.05);

  const images = await auditVisibleImages(page);
  expect(
    images.broken,
    `[${label}] broken <img> elements detected: ${JSON.stringify(images.broken)}`,
  ).toEqual([]);
  if (options.requireImages) {
    expect(
      images.totalVisible,
      `[${label}] expected at least 1 loaded visible <img>`,
    ).toBeGreaterThan(0);
  }

  const layout = await auditLayoutAndControls(page, options.scopeSelector);
  expect(
    layout.scrollWidth,
    `[${label}] horizontal overflow: scrollWidth=${layout.scrollWidth} > innerWidth=${layout.innerWidth}`,
  ).toBeLessThanOrEqual(layout.innerWidth + 1);
  expect(
    layout.visibleControls,
    `[${label}] expected visible interactive controls`,
  ).toBeGreaterThan(0);
  expect(
    layout.invalidControls,
    `[${label}] invalid or horizontally clipped interactive controls: ${JSON.stringify(layout.invalidControls)}`,
  ).toEqual([]);

  const record: RouteGateRecord = {
    profile,
    route,
    viewport: vp,
    theme,
    screenshot: fileName,
    pixels,
    images,
    layout,
  };
  options.records.push(record);
  return record;
}

async function attachSyntheticPngToAssistant(page: Page, drawer: Locator, name = 'gate-sample.png'): Promise<void> {
  const fileInput = drawer.locator('input[type="file"]');
  await expect(fileInput).toHaveCount(1);
  await fileInput.setInputFiles({
    name,
    mimeType: 'image/png',
    buffer: makeSyntheticPng(32, 24),
  });
  const thumbImg = drawer.locator(`img[alt="${name}"]`);
  await expect(thumbImg).toBeVisible();
  const dims = await thumbImg.evaluate((el: HTMLImageElement) => ({
    complete: el.complete,
    naturalWidth: el.naturalWidth,
    naturalHeight: el.naturalHeight,
  }));
  expect(dims.complete, 'assistant attachment thumbnail must finish loading').toBe(true);
  expect(dims.naturalWidth, 'assistant attachment thumbnail naturalWidth must be > 0').toBeGreaterThan(0);
  expect(dims.naturalHeight, 'assistant attachment thumbnail naturalHeight must be > 0').toBeGreaterThan(0);
}

async function assertImeReachable(
  page: Page,
  label: string,
  input: Locator,
  cta: Locator,
): Promise<{
  inputBox: { x: number; y: number; width: number; height: number };
  ctaBox: { x: number; y: number; width: number; height: number };
}> {
  const vp = page.viewportSize()!;
  await expect(input, `[${label}] IME input must be visible`).toBeVisible();
  await input.focus();
  await page.waitForTimeout(160);
  await expect(cta, `[${label}] IME primary CTA must be visible`).toBeVisible();

  const inputBox = await input.boundingBox();
  const ctaBox = await cta.boundingBox();
  expect(inputBox, `[${label}] IME input boundingBox missing`).not.toBeNull();
  expect(ctaBox, `[${label}] IME CTA boundingBox missing`).not.toBeNull();

  const ib = inputBox!;
  const cb = ctaBox!;
  expect(ib.width, `[${label}] input width must be > 0`).toBeGreaterThan(20);
  expect(ib.height, `[${label}] input height must be > 0`).toBeGreaterThan(16);
  expect(cb.width, `[${label}] CTA width must be > 0`).toBeGreaterThan(16);
  expect(cb.height, `[${label}] CTA height must be > 0`).toBeGreaterThan(16);

  expect(ib.x, `[${label}] input clipped left`).toBeGreaterThanOrEqual(-1);
  expect(ib.x + ib.width, `[${label}] input clipped right`).toBeLessThanOrEqual(vp.width + 1);
  expect(ib.y, `[${label}] input clipped top`).toBeGreaterThanOrEqual(-1);
  expect(ib.y + ib.height, `[${label}] input clipped bottom under IME`).toBeLessThanOrEqual(vp.height + 1);

  expect(cb.x, `[${label}] CTA clipped left`).toBeGreaterThanOrEqual(-1);
  expect(cb.x + cb.width, `[${label}] CTA clipped right`).toBeLessThanOrEqual(vp.width + 1);
  expect(cb.y, `[${label}] CTA clipped top`).toBeGreaterThanOrEqual(-1);
  expect(cb.y + cb.height, `[${label}] CTA clipped bottom under IME`).toBeLessThanOrEqual(vp.height + 1);

  return {
    inputBox: {
      x: Number(ib.x.toFixed(1)),
      y: Number(ib.y.toFixed(1)),
      width: Number(ib.width.toFixed(1)),
      height: Number(ib.height.toFixed(1)),
    },
    ctaBox: {
      x: Number(cb.x.toFixed(1)),
      y: Number(cb.y.toFixed(1)),
      width: Number(cb.width.toFixed(1)),
      height: Number(cb.height.toFixed(1)),
    },
  };
}

async function runSixRouteProfile(
  browser: Browser,
  baseURL: string,
  profile: string,
  opts: {
    viewport: { width: number; height: number };
    theme: 'light' | 'dark';
    isMobile?: boolean;
    hasTouch?: boolean;
    attachImageInAssistant?: boolean;
    records: RouteGateRecord[];
  },
): Promise<Map<VisualRouteKey, RouteGateRecord>> {
  const context: BrowserContext = await browser.newContext({
    baseURL,
    viewport: opts.viewport,
    colorScheme: opts.theme,
    isMobile: opts.isMobile ?? false,
    hasTouch: opts.hasTouch ?? false,
  });
  await acceptDisclaimer(context);
  const page = await context.newPage();
  const health = attachHealthTracker(page, {
    allowConsoleError: (text) => /Failed to fetch|ERR_CONNECTION_REFUSED|502|503/.test(text),
  });
  await applyThemePreference(page, opts.theme);
  await mockVisionAssistantRoutes(page);

  const byRoute = new Map<VisualRouteKey, RouteGateRecord>();
  try {
    // 1. Home
    await waitForAppReady(page);
    await waitForHomeDigestSettled(page);
    byRoute.set(
      'home',
      await captureAndVerifyRoute(page, profile, 'home', opts.theme, { records: opts.records }),
    );

    // 2. Forum
    const forumMain = await openForumClean(page, FIXTURE_FORUM_NAME);
    await expect(forumMain.locator('article').first()).toBeVisible();
    byRoute.set(
      'forum',
      await captureAndVerifyRoute(page, profile, 'forum', opts.theme, { records: opts.records }),
    );

    // 3. Thread with images
    const threadMain = await openThreadFromForum(page, forumMain);
    await expect(threadMain.locator('img').first()).toBeVisible();
    byRoute.set(
      'thread',
      await captureAndVerifyRoute(page, profile, 'thread', opts.theme, {
        requireImages: true,
        records: opts.records,
      }),
    );

    // 4. AI Assistant Drawer (with attached real PNG thumbnail when requested)
    const drawer = await openAssistantDrawer(page);
    if (opts.attachImageInAssistant) {
      await attachSyntheticPngToAssistant(page, drawer);
    }
    byRoute.set(
      'assistant',
      await captureAndVerifyRoute(page, profile, 'assistant', opts.theme, {
        requireImages: Boolean(opts.attachImageInAssistant),
        scopeSelector: ASSISTANT_SCOPE,
        records: opts.records,
      }),
    );
    await closeAssistantDrawer(page);

    // On mobile viewports, return from thread detail so the bottom nav is visible again.
    if (opts.viewport.width < 768) {
      const mobileNav = page.locator('[data-testid="mobile-bottom-nav"]');
      for (let attempt = 0; attempt < 3; attempt++) {
        if (await mobileNav.isVisible().catch(() => false)) break;
        const backBtn = page.getByRole('button', { name: /^返回/ }).first();
        if (await backBtn.isVisible().catch(() => false)) {
          await backBtn.click();
          await page.waitForTimeout(180);
        } else {
          await page.keyboard.press('Escape');
          await page.waitForTimeout(180);
        }
      }
      await expect(mobileNav).toBeVisible({ timeout: 5_000 });
    }

    // 5. ModHub / Patrol (rules & patrol console)
    // On mobile, helpers/app.ts navigateToPage('rules') still uses the legacy ModHub label
    // /吧规与判定规则/; current ModHubView renders "自动巡检与吧规".
    let patrolMain;
    if (opts.viewport.width < 768) {
      const mobileNav = page.locator('[data-testid="mobile-bottom-nav"]');
      await mobileNav.getByTestId('nav-item-mine').first().click();
      const mineMain = page.locator('main[aria-label="我的"]');
      await expect(mineMain).toBeVisible();
      await mineMain.getByTestId('mine-open-modhub').click();
      const hub = page.locator('main[aria-label="吧务工作台"]');
      await expect(hub).toBeVisible();
      await hub.getByRole('button', { name: /自动巡检与吧规/ }).first().click();
      patrolMain = page.locator('main[aria-label="规则与巡检"]');
      await expect(patrolMain).toBeVisible();
    } else {
      patrolMain = await navigateToPage(page, 'rules');
    }
    await expect(patrolMain).toBeVisible();
    byRoute.set(
      'patrol',
      await captureAndVerifyRoute(page, profile, 'patrol', opts.theme, { records: opts.records }),
    );

    // 6. Settings
    const settingsMain = await navigateToPage(page, 'settings');
    await expect(settingsMain).toBeVisible();
    byRoute.set(
      'settings',
      await captureAndVerifyRoute(page, profile, 'settings', opts.theme, { records: opts.records }),
    );

    health.assertClean(`visual-gate:${profile}`);
  } finally {
    await context.close();
  }
  return byRoute;
}

// ---------------------------------------------------------------------------
// Suite Entry
// ---------------------------------------------------------------------------

test.describe('Automated Visual & Multimodal Rendering Gate', () => {
  let ownServer: FreshServerHandle | undefined;
  let activeBaseUrl = '';
  const allRecords: RouteGateRecord[] = [];

  test.beforeAll(async () => {
    fs.mkdirSync(OUT_DIR, { recursive: true });
    const configured = process.env.TIEBA_PRIME_E2E_URL?.trim();
    if (configured) {
      try {
        await waitForServerHealth(configured, 2_500);
        activeBaseUrl = configured;
        return;
      } catch {
        // Fall through to spawn an isolated ephemeral fixture server.
      }
    }
    ownServer = await startFreshServer({ mode: 'desktop' });
    activeBaseUrl = ownServer.url;
  });

  test.afterAll(async () => {
    const summaryPath = path.join(OUT_DIR, 'metrics.json');
    fs.writeFileSync(
      summaryPath,
      JSON.stringify(
        {
          generatedAt: new Date().toISOString(),
          baseUrl: activeBaseUrl,
          records: allRecords,
        },
        null,
        2,
      ),
    );
    if (ownServer) {
      await ownServer.stop();
    }
  });

  test('enforces pixel variance, dark/light luminance delta, image integrity, layout & IME gates', async ({ browser }) => {
    test.setTimeout(180_000);

    // 1. Desktop 1440×900 Light
    const desktopLight = await runSixRouteProfile(browser, activeBaseUrl, 'desktop-light', {
      viewport: { width: 1440, height: 900 },
      theme: 'light',
      attachImageInAssistant: true,
      records: allRecords,
    });

    // 2. Desktop 1440×900 Dark
    const desktopDark = await runSixRouteProfile(browser, activeBaseUrl, 'desktop-dark', {
      viewport: { width: 1440, height: 900 },
      theme: 'dark',
      attachImageInAssistant: true,
      records: allRecords,
    });

    // Cross-theme gate: dark theme mean luminance MUST be genuinely darker than light on EVERY route.
    const luminanceDeltas: Record<string, { light: number; dark: number; delta: number }> = {};
    for (const route of ['home', 'forum', 'thread', 'patrol', 'assistant', 'settings'] as const) {
      const l = desktopLight.get(route)!;
      const d = desktopDark.get(route)!;
      const delta = Number((l.pixels.meanLuminance - d.pixels.meanLuminance).toFixed(2));
      luminanceDeltas[route] = {
        light: l.pixels.meanLuminance,
        dark: d.pixels.meanLuminance,
        delta,
      };
      expect(
        d.pixels.meanLuminance,
        `[${route}] dark theme meanLuminance (${d.pixels.meanLuminance}) must be significantly darker than light theme (${l.pixels.meanLuminance})`,
      ).toBeLessThan(l.pixels.meanLuminance - 40);
    }

    // 3. Mobile 360×800 Light
    await runSixRouteProfile(browser, activeBaseUrl, 'mobile-light', {
      viewport: { width: 360, height: 800 },
      theme: 'light',
      isMobile: true,
      hasTouch: true,
      attachImageInAssistant: true,
      records: allRecords,
    });

    // 4. Mobile 360×390 half-screen IME viewport
    const imeContext = await browser.newContext({
      baseURL: activeBaseUrl,
      viewport: { width: 360, height: 390 },
      colorScheme: 'light',
      isMobile: true,
      hasTouch: true,
    });
    await acceptDisclaimer(imeContext);
    const imePage = await imeContext.newPage();
    const imeHealth = attachHealthTracker(imePage, {
      allowConsoleError: (text) => /Failed to fetch|ERR_CONNECTION_REFUSED|502|503/.test(text),
    });
    await applyThemePreference(imePage, 'light');
    await mockVisionAssistantRoutes(imePage);

    try {
      await waitForAppReady(imePage);
      await waitForHomeDigestSettled(imePage);
      const forumMain = await openForumClean(imePage, FIXTURE_FORUM_NAME);
      const threadMain = await openThreadFromForum(imePage, forumMain);

      // 4a. Thread quick-reply composer inside 360×390 IME viewport
      const quickBar = threadMain.locator(SELECTORS.threadQuickReplyBar);
      await expect(quickBar).toBeVisible();
      await quickBar.getByRole('button', { name: /写一条回复/ }).click();
      const replyDialog = imePage.getByRole('dialog').last();
      await expect(replyDialog).toBeVisible({ timeout: 5_000 });
      const quickInput = replyDialog.locator('textarea, input[type="text"], input:not([type="hidden"])').first();
      const quickSendBtn = replyDialog.getByRole('button', { name: /发表|发送|发布|回复/ }).last();
      const threadIme = await assertImeReachable(imePage, 'mobile-ime/thread-reply', quickInput, quickSendBtn);
      const threadImeRecord = await captureAndVerifyRoute(imePage, 'mobile-ime', 'thread', 'light', {
        scopeSelector: '[role="dialog"]',
        records: allRecords,
      });
      threadImeRecord.imeReachability = { target: 'thread-quick-reply', ...threadIme };
      await imePage.keyboard.press('Escape');
      await expect(replyDialog).toBeHidden({ timeout: 5_000 });

      // 4b. AI Assistant Drawer composer + attached image preview inside 360×390 IME viewport
      const drawer = await openAssistantDrawer(imePage);
      await attachSyntheticPngToAssistant(imePage, drawer, 'ime-sample.png');
      const assistantInput = drawer.locator('textarea[aria-label="问助手"]');
      await assistantInput.fill('请分析这张图片');
      const assistantSend = drawer.getByRole('button', { name: '发送' });
      const assistantIme = await assertImeReachable(
        imePage,
        'mobile-ime/assistant-composer',
        assistantInput,
        assistantSend,
      );
      const assistantImeRecord = await captureAndVerifyRoute(imePage, 'mobile-ime', 'assistant', 'light', {
        requireImages: true,
        scopeSelector: ASSISTANT_SCOPE,
        records: allRecords,
      });
      assistantImeRecord.imeReachability = { target: 'assistant-composer', ...assistantIme };

      imeHealth.assertClean('visual-gate:mobile-ime');
    } finally {
      await imeContext.close();
    }

    // Print concise metrics table to test output so CI logs record exact numbers.
    console.log('[visual-gate] theme luminance deltas:', JSON.stringify(luminanceDeltas));
    for (const rec of allRecords) {
      console.log(
        `[visual-gate] ${rec.profile}/${rec.route}: lum=${rec.pixels.meanLuminance} std=${rec.pixels.luminanceStdDev} var=${rec.pixels.meanChannelVariance} colors=${rec.pixels.distinctColors} imgs=${rec.images.totalVisible}(broken=${rec.images.broken.length}) overflow=${rec.layout.overflowPx}px controls=${rec.layout.visibleControls}`,
      );
    }
  });
});
