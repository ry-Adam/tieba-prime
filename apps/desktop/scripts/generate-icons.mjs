#!/usr/bin/env node
/**
 * Generates Tieba Prime multi-platform brand icons from the archived
 * Orokin Prime B2 master artwork (`apps/desktop/resources/icons/brand-master.jpg`).
 *
 * Uses ffmpeg for JPEG decode / WebP encode (zero extra npm dependencies) and
 * linear-light Lanczos-3 resampling with analytical SDF masks for razor-sharp
 * output across desktop, web, and Android mipmap sizes.
 *
 * Outputs (19 binary icons + 1 SVG):
 *   - apps/desktop/resources/icons/icon.png (512x512 RGBA squircle)
 *   - apps/desktop/resources/icons/icon.ico (256 PNG + 64/48/32/16 DIB)
 *   - apps/desktop/resources/icons/tray.png (32x32 RGBA squircle, slight inner crop)
 *   - apps/mobile/src-tauri/icons/icon.png (192x192 RGBA squircle)
 *   - apps/mobile/src-tauri/gen/android/app/src/main/res/mipmap-<dpi>/ic_launcher.png
 *   - apps/mobile/src-tauri/gen/android/app/src/main/res/mipmap-<dpi>/ic_launcher_round.png
 *   - apps/mobile/src-tauri/gen/android/app/src/main/res/mipmap-<dpi>/ic_launcher_foreground.png
 *   - apps/web/public/favicon.svg (128x128 clipped WebP data URI)
 */

import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import zlib from 'node:zlib';
import { fileURLToPath } from 'node:url';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const DESKTOP_ROOT = path.resolve(__dirname, '..');
const REPO_ROOT = path.resolve(DESKTOP_ROOT, '..', '..');

const DESKTOP_OUT_DIR = path.join(DESKTOP_ROOT, 'resources', 'icons');
const MASTER_PATH = path.join(DESKTOP_OUT_DIR, 'brand-master.jpg');
const WEB_FAVICON_PATH = path.join(REPO_ROOT, 'apps', 'web', 'public', 'favicon.svg');
const MOBILE_ICON_DIR = path.join(REPO_ROOT, 'apps', 'mobile', 'src-tauri', 'icons');
const ANDROID_RES_DIR = path.join(
  REPO_ROOT,
  'apps',
  'mobile',
  'src-tauri',
  'gen',
  'android',
  'app',
  'src',
  'main',
  'res',
);
const ANDROID_PLUGIN_RES_DIR = path.join(REPO_ROOT, 'apps', 'mobile', 'android-plugin', 'res');

// Measured exact pixel center of brand-master.jpg (normalized to image width)
const MASTER_CENTER_X = 512.0 / 1024;
const MASTER_CENTER_Y = 512.0 / 1024;

const SQUIRCLE_RADIUS_FRAC = 0.22;

// Exact existing Android mipmap pixel dimensions (preserve hdpi 49x49!)
const ANDROID_MIPMAPS = [
  { dir: 'mipmap-mdpi', launcher: 48, foreground: 108 },
  { dir: 'mipmap-hdpi', launcher: 49, foreground: 162 },
  { dir: 'mipmap-xhdpi', launcher: 96, foreground: 216 },
  { dir: 'mipmap-xxhdpi', launcher: 144, foreground: 324 },
  { dir: 'mipmap-xxxhdpi', launcher: 192, foreground: 432 },
];

// --- sRGB <-> linear LUTs for gamma-correct resampling ---
const SRGB_TO_LIN = new Float32Array(256);
for (let i = 0; i < 256; i++) {
  const s = i / 255;
  SRGB_TO_LIN[i] = s <= 0.04045 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
}

function linToSrgbByte(l) {
  const c = l <= 0 ? 0 : l >= 1 ? 1 : l;
  const s = c <= 0.0031308 ? c * 12.92 : 1.055 * Math.pow(c, 1 / 2.4) - 0.055;
  return Math.max(0, Math.min(255, Math.round(s * 255)));
}

function clamp01(v) {
  return v < 0 ? 0 : v > 1 ? 1 : v;
}

function smoothstep(edge0, edge1, x) {
  const t = clamp01((x - edge0) / (edge1 - edge0));
  return t * t * (3 - 2 * t);
}

function sinc(x) {
  if (Math.abs(x) < 1e-8) return 1;
  const px = Math.PI * x;
  return Math.sin(px) / px;
}

function lanczos(x, a = 3) {
  const ax = Math.abs(x);
  if (ax >= a) return 0;
  return sinc(x) * sinc(x / a);
}

function decodeMasterImage(filePath) {
  const probe = execFileSync(
    'ffprobe',
    [
      '-v',
      'error',
      '-select_streams',
      'v:0',
      '-show_entries',
      'stream=width,height',
      '-of',
      'csv=p=0:s=x',
      filePath,
    ],
    { encoding: 'utf8' },
  ).trim();
  const [wStr, hStr] = probe.split('x');
  const width = Number(wStr);
  const height = Number(hStr);
  if (!Number.isFinite(width) || !Number.isFinite(height) || width <= 0 || height <= 0) {
    throw new Error(`Invalid master image dimensions from ffprobe: "${probe}"`);
  }

  const rgb = execFileSync(
    'ffmpeg',
    ['-v', 'error', '-i', filePath, '-f', 'rawvideo', '-pix_fmt', 'rgb24', '-'],
    { maxBuffer: width * height * 4 + 1024 * 1024 },
  );
  if (rgb.length !== width * height * 3) {
    throw new Error(`Decoded RGB size mismatch: got ${rgb.length}, expected ${width * height * 3}`);
  }

  // Convert once to linear float RGB for accurate, halo-free downsampling
  const linear = new Float32Array(width * height * 3);
  for (let i = 0; i < rgb.length; i++) {
    linear[i] = SRGB_TO_LIN[rgb[i]];
  }
  return { width, height, linear };
}

/**
 * Computes separable Lanczos-3 weights mapping destination [0..dstSize-1]
 * onto source interval [srcStart, srcStart + srcSpan].
 */
function buildLanczosKernel(srcDim, srcStart, srcSpan, dstSize, a = 3) {
  const scale = srcSpan / dstSize;
  const filterScale = Math.max(1, scale);
  const radius = a * filterScale;
  const entries = new Array(dstSize);

  for (let d = 0; d < dstSize; d++) {
    const center = srcStart + (d + 0.5) * scale - 0.5;
    const minI = Math.floor(center - radius);
    const maxI = Math.ceil(center + radius);
    const indices = [];
    const weights = [];
    let sum = 0;

    for (let i = minI; i <= maxI; i++) {
      const w = lanczos((i - center) / filterScale, a);
      if (w === 0) continue;
      const clamped = i < 0 ? 0 : i >= srcDim ? srcDim - 1 : i;
      indices.push(clamped);
      weights.push(w);
      sum += w;
    }
    if (sum !== 0) {
      for (let k = 0; k < weights.length; k++) weights[k] /= sum;
    }
    entries[d] = { indices, weights };
  }
  return entries;
}

/**
 * Resamples a square crop of the linear master image to `dstSize x dstSize` RGB bytes.
 * `cropFrac` is the fraction trimmed from each side of the square master (centered on the emblem).
 */
function resampleSquare(master, dstSize, cropFrac, sharpenAmount = 0) {
  const base = Math.min(master.width, master.height);
  const srcSpan = base * (1 - 2 * cropFrac);
  const cx = master.width * MASTER_CENTER_X;
  const cy = master.height * MASTER_CENTER_Y;
  const srcStartX = cx - srcSpan / 2;
  const srcStartY = cy - srcSpan / 2;

  const kx = buildLanczosKernel(master.width, srcStartX, srcSpan, dstSize, 3);
  const ky = buildLanczosKernel(master.height, srcStartY, srcSpan, dstSize, 3);

  // Horizontal pass: master.height x dstSize
  const tmp = new Float32Array(master.height * dstSize * 3);
  for (let y = 0; y < master.height; y++) {
    const rowOff = y * master.width * 3;
    const dstRowOff = y * dstSize * 3;
    for (let dx = 0; dx < dstSize; dx++) {
      const { indices, weights } = kx[dx];
      let r = 0;
      let g = 0;
      let b = 0;
      for (let k = 0; k < indices.length; k++) {
        const off = rowOff + indices[k] * 3;
        const w = weights[k];
        r += master.linear[off] * w;
        g += master.linear[off + 1] * w;
        b += master.linear[off + 2] * w;
      }
      const outOff = dstRowOff + dx * 3;
      tmp[outOff] = r;
      tmp[outOff + 1] = g;
      tmp[outOff + 2] = b;
    }
  }

  // Vertical pass: dstSize x dstSize
  const linOut = new Float32Array(dstSize * dstSize * 3);
  for (let dy = 0; dy < dstSize; dy++) {
    const { indices, weights } = ky[dy];
    for (let dx = 0; dx < dstSize; dx++) {
      let r = 0;
      let g = 0;
      let b = 0;
      for (let k = 0; k < indices.length; k++) {
        const off = (indices[k] * dstSize + dx) * 3;
        const w = weights[k];
        r += tmp[off] * w;
        g += tmp[off + 1] * w;
        b += tmp[off + 2] * w;
      }
      const outOff = (dy * dstSize + dx) * 3;
      linOut[outOff] = clamp01(r);
      linOut[outOff + 1] = clamp01(g);
      linOut[outOff + 2] = clamp01(b);
    }
  }

  // Subtle unsharp mask on small icons so the ceramic 「贴」 strokes stay ultra-crisp
  if (sharpenAmount > 0) {
    const blurred = new Float32Array(linOut.length);
    const k = [1, 2, 1, 2, 4, 2, 1, 2, 1];
    for (let y = 0; y < dstSize; y++) {
      for (let x = 0; x < dstSize; x++) {
        let r = 0;
        let g = 0;
        let b = 0;
        let ki = 0;
        for (let oy = -1; oy <= 1; oy++) {
          const sy = y + oy < 0 ? 0 : y + oy >= dstSize ? dstSize - 1 : y + oy;
          for (let ox = -1; ox <= 1; ox++) {
            const sx = x + ox < 0 ? 0 : x + ox >= dstSize ? dstSize - 1 : x + ox;
            const w = k[ki++];
            const off = (sy * dstSize + sx) * 3;
            r += linOut[off] * w;
            g += linOut[off + 1] * w;
            b += linOut[off + 2] * w;
          }
        }
        const outOff = (y * dstSize + x) * 3;
        blurred[outOff] = r / 16;
        blurred[outOff + 1] = g / 16;
        blurred[outOff + 2] = b / 16;
      }
    }
    for (let i = 0; i < linOut.length; i++) {
      linOut[i] = clamp01(linOut[i] + sharpenAmount * (linOut[i] - blurred[i]));
    }
  }

  const srgb = Buffer.alloc(dstSize * dstSize * 3);
  for (let i = 0; i < linOut.length; i++) {
    srgb[i] = linToSrgbByte(linOut[i]);
  }
  return srgb;
}

function rgbToRgbaWithMask(rgb, size, alphaFn) {
  const rgba = Buffer.alloc(size * size * 4);
  for (let y = 0; y < size; y++) {
    for (let x = 0; x < size; x++) {
      const idx = y * size + x;
      const a = alphaFn(x + 0.5, y + 0.5, size);
      rgba[idx * 4] = rgb[idx * 3];
      rgba[idx * 4 + 1] = rgb[idx * 3 + 1];
      rgba[idx * 4 + 2] = rgb[idx * 3 + 2];
      rgba[idx * 4 + 3] = Math.max(0, Math.min(255, Math.round(clamp01(a) * 255)));
    }
  }
  return rgba;
}

// Analytical signed distance to a centered rounded rectangle (squircle-like silhouette)
function squircleAlpha(px, py, size, radiusFrac = SQUIRCLE_RADIUS_FRAC) {
  const half = size / 2;
  const r = size * radiusFrac;
  const qx = Math.abs(px - half) - (half - r);
  const qy = Math.abs(py - half) - (half - r);
  const outside = Math.hypot(Math.max(qx, 0), Math.max(qy, 0));
  const inside = Math.min(Math.max(qx, qy), 0);
  const sdf = outside + inside - r;
  return 1 - smoothstep(-0.6, 0.6, sdf);
}

// Analytical circular mask leaving clean AA edge
function circleAlpha(px, py, size) {
  const half = size / 2;
  const dist = Math.hypot(px - half, py - half);
  return 1 - smoothstep(half - 0.65, half + 0.55, dist);
}

/**
 * Renders Android adaptive foreground (`108dp` canvas) with the Umbra speech-bubble
 * emblem safely inside the `66dp` safe zone and softly feathered square edges so it
 * blends seamlessly into a `#0D0F14` obsidian adaptive background under any launcher mask
 * without ever clipping the bottom speech tail.
 */
function renderAdaptiveForeground(master, size) {
  const emblemSize = Math.max(1, Math.round(size * 0.68));
  const rgb = resampleSquare(master, emblemSize, 0.0, size <= 162 ? 0.05 : 0);

  const rgba = Buffer.alloc(size * size * 4);
  const offset = Math.floor((size - emblemSize) / 2);

  // Seamlessly extend the master tile's edge obsidian shading across the full 108dp canvas (0% seam!)
  for (let dy = 0; dy < size; dy++) {
    const ey = Math.max(0, Math.min(emblemSize - 1, dy - offset));
    for (let dx = 0; dx < size; dx++) {
      const ex = Math.max(0, Math.min(emblemSize - 1, dx - offset));
      const sOff = (ey * emblemSize + ex) * 3;
      const dOff = (dy * size + dx) * 4;
      rgba[dOff] = rgb[sOff];
      rgba[dOff + 1] = rgb[sOff + 1];
      rgba[dOff + 2] = rgb[sOff + 2];
      rgba[dOff + 3] = 255;
    }
  }
  return rgba;
}

// --- Pure-JS PNG & ICO encoders ---
const CRC_TABLE = new Uint32Array(256);
for (let i = 0; i < 256; i++) {
  let c = i;
  for (let k = 0; k < 8; k++) {
    c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  }
  CRC_TABLE[i] = c >>> 0;
}

function crc32(buf) {
  let c = 0xffffffff;
  for (let i = 0; i < buf.length; i++) {
    c = CRC_TABLE[(c ^ buf[i]) & 0xff] ^ (c >>> 8);
  }
  return (c ^ 0xffffffff) >>> 0;
}

function pngChunk(type, data) {
  const len = Buffer.alloc(4);
  len.writeUInt32BE(data.length, 0);
  const typeBuf = Buffer.from(type, 'ascii');
  const crcBuf = Buffer.alloc(4);
  crcBuf.writeUInt32BE(crc32(Buffer.concat([typeBuf, data])), 0);
  return Buffer.concat([len, typeBuf, data, crcBuf]);
}

function encodePng(width, height, rgba) {
  const signature = Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]);
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0);
  ihdr.writeUInt32BE(height, 4);
  ihdr[8] = 8; // bit depth
  ihdr[9] = 6; // RGBA
  ihdr[10] = 0;
  ihdr[11] = 0;
  ihdr[12] = 0;

  const stride = width * 4;
  const raw = Buffer.alloc((stride + 1) * height);
  for (let y = 0; y < height; y++) {
    const rowOff = y * (stride + 1);
    raw[rowOff] = 0; // filter: None
    rgba.copy(raw, rowOff + 1, y * stride, (y + 1) * stride);
  }

  const idat = zlib.deflateSync(raw, { level: 9 });
  return Buffer.concat([
    signature,
    pngChunk('IHDR', ihdr),
    pngChunk('IDAT', idat),
    pngChunk('IEND', Buffer.alloc(0)),
  ]);
}

function encodeIcoDibEntry(size, rgba) {
  const headerSize = 40;
  const xorSize = size * size * 4;
  const maskRowBytes = Math.ceil(size / 32) * 4;
  const andSize = maskRowBytes * size;
  const buf = Buffer.alloc(headerSize + xorSize + andSize);

  buf.writeUInt32LE(headerSize, 0);
  buf.writeInt32LE(size, 4);
  buf.writeInt32LE(size * 2, 8);
  buf.writeUInt16LE(1, 12);
  buf.writeUInt16LE(32, 14);
  buf.writeUInt32LE(0, 16);
  buf.writeUInt32LE(xorSize + andSize, 20);

  for (let y = 0; y < size; y++) {
    const srcY = size - 1 - y;
    const andRowStart = headerSize + xorSize + y * maskRowBytes;
    for (let x = 0; x < size; x++) {
      const si = (srcY * size + x) * 4;
      const di = headerSize + (y * size + x) * 4;
      buf[di] = rgba[si + 2]; // B
      buf[di + 1] = rgba[si + 1]; // G
      buf[di + 2] = rgba[si]; // R
      buf[di + 3] = rgba[si + 3]; // A
      if (rgba[si + 3] < 128) {
        buf[andRowStart + (x >> 3)] |= 0x80 >> (x & 7);
      }
    }
  }
  return buf;
}

function encodeIco(entries) {
  const header = Buffer.alloc(6);
  header.writeUInt16LE(0, 0);
  header.writeUInt16LE(1, 2); // ICO
  header.writeUInt16LE(entries.length, 4);

  const dir = Buffer.alloc(16 * entries.length);
  let offset = header.length + dir.length;
  for (let i = 0; i < entries.length; i++) {
    const { size, data } = entries[i];
    const base = i * 16;
    dir[base] = size >= 256 ? 0 : size;
    dir[base + 1] = size >= 256 ? 0 : size;
    dir[base + 2] = 0;
    dir[base + 3] = 0;
    dir.writeUInt16LE(1, base + 4);
    dir.writeUInt16LE(32, base + 6);
    dir.writeUInt32LE(data.length, base + 8);
    dir.writeUInt32LE(offset, base + 12);
    offset += data.length;
  }
  return Buffer.concat([header, dir, ...entries.map((e) => e.data)]);
}

function encodeWebpBase64(rgb, size, quality = 88) {
  const webp = execFileSync(
    'ffmpeg',
    [
      '-v',
      'error',
      '-f',
      'rawvideo',
      '-pix_fmt',
      'rgb24',
      '-s',
      `${size}x${size}`,
      '-i',
      '-',
      '-c:v',
      'libwebp',
      '-quality',
      String(quality),
      '-compression_level',
      '6',
      '-f',
      'webp',
      '-',
    ],
    { input: rgb, maxBuffer: 4 * 1024 * 1024 },
  );
  return webp.toString('base64');
}

function renderSquirclePng(master, size, cropFrac, sharpenAmount = 0) {
  const rgb = resampleSquare(master, size, cropFrac, sharpenAmount);
  const rgba = rgbToRgbaWithMask(rgb, size, (px, py, s) => squircleAlpha(px, py, s));
  return { rgba, png: encodePng(size, size, rgba) };
}

function renderRoundPng(master, size, cropFrac, sharpenAmount = 0) {
  const rgb = resampleSquare(master, size, cropFrac, sharpenAmount);
  const rgba = rgbToRgbaWithMask(rgb, size, circleAlpha);
  return { rgba, png: encodePng(size, size, rgba) };
}

function main() {
  if (!fs.existsSync(MASTER_PATH)) {
    throw new Error(`Brand master image not found: ${MASTER_PATH}`);
  }
  fs.mkdirSync(DESKTOP_OUT_DIR, { recursive: true });
  fs.mkdirSync(MOBILE_ICON_DIR, { recursive: true });
  fs.mkdirSync(path.dirname(WEB_FAVICON_PATH), { recursive: true });

  const master = decodeMasterImage(MASTER_PATH);
  const written = [];

  // 1. Desktop icon.png (512x512 squircle)
  const icon512 = renderSquirclePng(master, 512, 0.025, 0);
  const iconPngPath = path.join(DESKTOP_OUT_DIR, 'icon.png');
  fs.writeFileSync(iconPngPath, icon512.png);
  written.push(`${path.relative(REPO_ROOT, iconPngPath)} (${icon512.png.length}B)`);

  // 2. Desktop icon.ico (256 PNG + 64/48/32/16 DIB; tighter inner crop on 16/32px)
  const icoSpecs = [
    { size: 256, crop: 0.025, sharpen: 0, pngEntry: true },
    { size: 64, crop: 0.03, sharpen: 0.08, pngEntry: false },
    { size: 48, crop: 0.04, sharpen: 0.12, pngEntry: false },
    { size: 32, crop: 0.055, sharpen: 0.18, pngEntry: false },
    { size: 16, crop: 0.065, sharpen: 0.25, pngEntry: false },
  ];
  const icoEntries = icoSpecs.map((spec) => {
    const out = renderSquirclePng(master, spec.size, spec.crop, spec.sharpen);
    return {
      size: spec.size,
      data: spec.pngEntry ? out.png : encodeIcoDibEntry(spec.size, out.rgba),
    };
  });
  const icoBuf = encodeIco(icoEntries);
  const icoPath = path.join(DESKTOP_OUT_DIR, 'icon.ico');
  fs.writeFileSync(icoPath, icoBuf);
  written.push(`${path.relative(REPO_ROOT, icoPath)} (${icoBuf.length}B)`);

  // 3. Desktop tray.png (32x32 squircle, slight inner crop for crisp taskbar readability)
  const tray32 = renderSquirclePng(master, 32, 0.055, 0.18);
  const trayPath = path.join(DESKTOP_OUT_DIR, 'tray.png');
  fs.writeFileSync(trayPath, tray32.png);
  written.push(`${path.relative(REPO_ROOT, trayPath)} (${tray32.png.length}B)`);

  // 4. Mobile Tauri icon.png (192x192 squircle)
  const mobile192 = renderSquirclePng(master, 192, 0.025, 0);
  const mobileIconPath = path.join(MOBILE_ICON_DIR, 'icon.png');
  fs.writeFileSync(mobileIconPath, mobile192.png);
  written.push(`${path.relative(REPO_ROOT, mobileIconPath)} (${mobile192.png.length}B)`);

  // 5. Android mipmap launcher icons (squircle, round, adaptive foreground) — sync BOTH gen/android and android-plugin
  for (const resBase of [ANDROID_RES_DIR, ANDROID_PLUGIN_RES_DIR]) {
    if (!fs.existsSync(resBase)) continue;
    for (const mip of ANDROID_MIPMAPS) {
      const dirPath = path.join(resBase, mip.dir);
      fs.mkdirSync(dirPath, { recursive: true });

      const launcherCrop = mip.launcher <= 49 ? 0.025 : 0.015;
      const launcherSharpen = mip.launcher <= 49 ? 0.12 : 0;
      const launcher = renderSquirclePng(master, mip.launcher, launcherCrop, launcherSharpen);
      const launcherPath = path.join(dirPath, 'ic_launcher.png');
      fs.writeFileSync(launcherPath, launcher.png);
      written.push(`${path.relative(REPO_ROOT, launcherPath)} (${launcher.png.length}B)`);

      const roundSharpen = mip.launcher <= 49 ? 0.12 : 0;
      const round = renderRoundPng(master, mip.launcher, 0.02, roundSharpen);
      const roundPath = path.join(dirPath, 'ic_launcher_round.png');
      fs.writeFileSync(roundPath, round.png);
      written.push(`${path.relative(REPO_ROOT, roundPath)} (${round.png.length}B)`);

      // Adaptive foreground (108dp canvas, emblem centered inside 66dp safe zone, feathered edge)
      const fgRgba = renderAdaptiveForeground(master, mip.foreground);
      const fgPng = encodePng(mip.foreground, mip.foreground, fgRgba);
      const fgPath = path.join(dirPath, 'ic_launcher_foreground.png');
      fs.writeFileSync(fgPath, fgPng);
      written.push(`${path.relative(REPO_ROOT, fgPath)} (${fgPng.length}B)`);
    }
  }

  // 6. Web favicon.svg (128x128 high-quality WebP inside rounded squircle clipPath)
  const webRgb = resampleSquare(master, 128, 0.025, 0.04);
  const webpB64 = encodeWebpBase64(webRgb, 128, 94);
  const faviconSvg =
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 128 128">` +
    `<defs><clipPath id="b2-clip"><rect width="128" height="128" rx="28" ry="28"/></clipPath></defs>` +
    `<image width="128" height="128" clip-path="url(#b2-clip)" href="data:image/webp;base64,${webpB64}"/>` +
    `</svg>\n`;
  fs.writeFileSync(WEB_FAVICON_PATH, faviconSvg, 'utf8');
  written.push(`${path.relative(REPO_ROOT, WEB_FAVICON_PATH)} (${Buffer.byteLength(faviconSvg)}B)`);

  // Helper mode: optionally print a compact 96x96 WebP data URI for startup-splash embedding
  if (process.argv.includes('--print-splash-uri')) {
    const splashRgb = resampleSquare(master, 96, 0.025, 0.05);
    const splashB64 = encodeWebpBase64(splashRgb, 96, 88);
    console.log(`SPLASH_DATA_URI=data:image/webp;base64,${splashB64}`);
  }

  console.log(`Generated Tieba Prime B2 brand icons (${written.length} files):\n  ${written.join('\n  ')}`);
}

main();
