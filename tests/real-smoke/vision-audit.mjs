#!/usr/bin/env node
/**
 * Persisted LLM-Vision visual audit CLI for mobile/desktop UI screenshots.
 *
 * Zero new npm dependencies — uses native Node fetch, crypto, fs, and path.
 *
 * Modes:
 *   Mode A — Live Vision LLM API:
 *     Activated when VISION_BASE_URL and VISION_MODEL are set (unless --prepare-bundle).
 *     Auth header is read from the env var named by VISION_AUTH_ENV, or OPENAI_API_KEY.
 *     Uses a SHA-256 frame cache (image bytes + rubric version) for instant reruns.
 *
 *   Mode B — Offline Agent-Inspect / Review Bundle (--prepare-bundle or no endpoint):
 *     Scans PNGs, deduplicates identical frames by SHA-256, parses PNG IHDR dimensions,
 *     flags trivial anomalies (0-byte/corrupt PNG, tiny <10KB blank/solid screen suspect),
 *     and writes VISION_REVIEW_BUNDLE.md and VISION_REVIEW_BUNDLE.json.
 */

import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';

const RUBRIC_VERSION = 'v1.0.0';
const TINY_PNG_BYTES = 10 * 1024;
const PNG_SIGNATURE = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);

const VISUAL_RUBRIC_DIMENSIONS = [
  'text_truncation_ellipsis_bug',
  'overlapping_controls',
  'clipped_buttons_or_headers',
  'keyboard_ime_occlusion',
  'safe_area_notch_collision',
  'broken_or_blank_images',
  'unreadable_contrast_dark_light',
  'cramped_squished_tables_or_grids',
];

const VISION_SYSTEM_PROMPT = `You are a strict mobile UI visual QA auditor.
Evaluate the provided screenshot against these 8 dimensions:
1. text_truncation_ellipsis_bug: unintended truncation, clipped glyphs, or mid-word ellipsis bugs
2. overlapping_controls: buttons, badges, labels, tabs, or sheets overlapping each other
3. clipped_buttons_or_headers: CTAs, headers, footers, or dialogs clipped by viewport edges
4. keyboard_ime_occlusion: active inputs, composers, or action bars hidden behind soft keyboard/IME
5. safe_area_notch_collision: content colliding with top notch/status bar or bottom home indicator
6. broken_or_blank_images: broken image icons, missing avatars, blank white/black screens
7. unreadable_contrast_dark_light: low-contrast text or icons in dark or light mode
8. cramped_squished_tables_or_grids: squished columns, vertical character wrapping, unreadable grids

Respond with STRICT JSON only (no markdown fences):
{
  "verdict": "pass" | "warn" | "fail",
  "score": 1-10,
  "issues": [
    {
      "severity": "P0" | "P1" | "P2" | "P3",
      "category": "<one of the 8 dimensions>",
      "description": "<concise specific observation>",
      "region": "<e.g. top header, bottom composer, center list>"
    }
  ]
}`;

function printHelp() {
  console.log(`Usage: node tests/real-smoke/vision-audit.mjs (--dir <dir> | --manifest <file>) [options]

Options:
  --dir <screenshot-dir>   Directory to recursively scan for .png screenshots
  --manifest <path>        JSON manifest listing screenshot paths
  --out-dir <dir>          Output directory (default: tests/real-smoke/artifacts/vision)
  --cache <path>           SHA-256 vision cache JSON path (default: <out-dir>/vision-cache.json)
  --concurrency <n>        Max concurrent Vision LLM requests (default: 3)
  --max-images <n>         Limit number of unique screenshots to audit
  --prepare-bundle         Generate offline multimodal review bundle (Mode B)
  --fail-on-p1             Exit 1 if any P0 or P1 issue is found
  -h, --help               Show this help and exit

Environment (Mode A — Live Vision LLM API):
  VISION_BASE_URL          OpenAI-compatible base URL (e.g. https://api.openai.com/v1)
  VISION_MODEL             Vision model ID
  VISION_AUTH_ENV          Optional env var name containing the Bearer token (default: OPENAI_API_KEY)`);
}

function parseArgs(argv) {
  const opts = {
    dir: null,
    manifest: null,
    outDir: path.join('tests', 'real-smoke', 'artifacts', 'vision'),
    cachePath: null,
    concurrency: 3,
    maxImages: Infinity,
    prepareBundle: false,
    failOnP1: false,
    help: false,
  };

  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === '-h' || a === '--help') {
      opts.help = true;
    } else if (a === '--dir' && argv[i + 1]) {
      opts.dir = path.resolve(argv[++i]);
    } else if (a === '--manifest' && argv[i + 1]) {
      opts.manifest = path.resolve(argv[++i]);
    } else if (a === '--out-dir' && argv[i + 1]) {
      opts.outDir = path.resolve(argv[++i]);
    } else if (a === '--cache' && argv[i + 1]) {
      opts.cachePath = path.resolve(argv[++i]);
    } else if (a === '--concurrency' && argv[i + 1]) {
      const n = Number.parseInt(argv[++i], 10);
      if (!Number.isFinite(n) || n < 1) throw new Error(`Invalid --concurrency: ${argv[i]}`);
      opts.concurrency = n;
    } else if (a === '--max-images' && argv[i + 1]) {
      const n = Number.parseInt(argv[++i], 10);
      if (!Number.isFinite(n) || n < 1) throw new Error(`Invalid --max-images: ${argv[i]}`);
      opts.maxImages = n;
    } else if (a === '--prepare-bundle') {
      opts.prepareBundle = true;
    } else if (a === '--fail-on-p1') {
      opts.failOnP1 = true;
    } else {
      throw new Error(`Unknown or incomplete argument: ${a}`);
    }
  }

  if (!opts.cachePath) {
    opts.cachePath = path.join(opts.outDir, 'vision-cache.json');
  }
  return opts;
}

function walkPngs(dir, out = []) {
  for (const ent of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, ent.name);
    if (ent.isDirectory()) walkPngs(full, out);
    else if (/\.png$/i.test(ent.name)) out.push(full);
  }
  return out;
}

function collectImagePaths(opts) {
  if (opts.dir) {
    if (!fs.existsSync(opts.dir)) throw new Error(`Screenshot directory not found: ${opts.dir}`);
    return walkPngs(opts.dir).sort();
  }
  if (opts.manifest) {
    if (!fs.existsSync(opts.manifest)) throw new Error(`Manifest file not found: ${opts.manifest}`);
    const baseDir = path.dirname(opts.manifest);
    const parsed = JSON.parse(fs.readFileSync(opts.manifest, 'utf8'));
    const rawItems = Array.isArray(parsed)
      ? parsed
      : Array.isArray(parsed.images)
        ? parsed.images
        : Array.isArray(parsed.screenshots)
          ? parsed.screenshots
          : [];
    const out = [];
    for (const item of rawItems) {
      const rel = typeof item === 'string' ? item : item?.path || item?.screenshot || item?.file;
      if (!rel) continue;
      out.push(path.isAbsolute(rel) ? rel : path.resolve(baseDir, rel));
    }
    return out;
  }
  throw new Error('Must specify either --dir <screenshot-dir> or --manifest <manifest.json>');
}

function parsePngIhdr(buf) {
  if (buf.length < 24) {
    return { valid: false, width: 0, height: 0, bitDepth: 0, colorType: 0, error: 'too_short' };
  }
  if (!buf.subarray(0, 8).equals(PNG_SIGNATURE)) {
    return { valid: false, width: 0, height: 0, bitDepth: 0, colorType: 0, error: 'bad_png_signature' };
  }
  const chunkType = buf.subarray(12, 16).toString('ascii');
  if (chunkType !== 'IHDR') {
    return { valid: false, width: 0, height: 0, bitDepth: 0, colorType: 0, error: 'missing_ihdr' };
  }
  return {
    valid: true,
    width: buf.readUInt32BE(16),
    height: buf.readUInt32BE(20),
    bitDepth: buf.readUInt8(24),
    colorType: buf.readUInt8(25),
    error: null,
  };
}

function computeCacheKey(sha256) {
  return `${RUBRIC_VERSION}:${sha256}`;
}

function loadCache(cachePath) {
  if (!fs.existsSync(cachePath)) {
    return { version: RUBRIC_VERSION, entries: {} };
  }
  try {
    const data = JSON.parse(fs.readFileSync(cachePath, 'utf8'));
    if (data && typeof data.entries === 'object' && data.entries !== null) {
      return data;
    }
  } catch {
    // Corrupt cache is safely ignored and rebuilt
  }
  return { version: RUBRIC_VERSION, entries: {} };
}

function saveCache(cachePath, cache) {
  fs.mkdirSync(path.dirname(cachePath), { recursive: true });
  fs.writeFileSync(cachePath, JSON.stringify(cache, null, 2) + '\n', 'utf8');
}

function analyzeFrames(imagePaths, rootDirForLabel) {
  const frames = [];
  const byHash = new Map();
  let duplicateCount = 0;

  for (const fullPath of imagePaths) {
    const rel = rootDirForLabel ? path.relative(rootDirForLabel, fullPath).replace(/\\/g, '/') : path.basename(fullPath);
    if (!fs.existsSync(fullPath)) {
      frames.push({
        path: fullPath,
        label: rel,
        exists: false,
        bytes: 0,
        sha256: null,
        ihdr: { valid: false, width: 0, height: 0, error: 'missing_file' },
        duplicateOf: null,
        anomalies: ['missing_file'],
      });
      continue;
    }

    const buf = fs.readFileSync(fullPath);
    const sha256 = crypto.createHash('sha256').update(buf).digest('hex');
    const ihdr = parsePngIhdr(buf);
    const anomalies = [];

    if (buf.length === 0) anomalies.push('zero_byte_png');
    else if (!ihdr.valid) anomalies.push(`corrupt_png:${ihdr.error}`);
    else if (buf.length < TINY_PNG_BYTES) anomalies.push('tiny_png_blank_or_solid_suspect');

    let duplicateOf = null;
    if (byHash.has(sha256)) {
      duplicateOf = byHash.get(sha256);
      duplicateCount++;
    } else {
      byHash.set(sha256, fullPath);
    }

    frames.push({
      path: fullPath,
      label: rel,
      exists: true,
      bytes: buf.length,
      sha256,
      ihdr,
      duplicateOf,
      anomalies,
    });
  }

  return { frames, uniqueCount: byHash.size, duplicateCount };
}

function extractJsonObject(text) {
  const trimmed = String(text || '').trim();
  const fenced = trimmed.match(/```(?:json)?\s*([\s\S]*?)```/i);
  const candidate = fenced ? fenced[1].trim() : trimmed;
  try {
    return JSON.parse(candidate);
  } catch {
    const first = candidate.indexOf('{');
    const last = candidate.lastIndexOf('}');
    if (first !== -1 && last > first) {
      return JSON.parse(candidate.slice(first, last + 1));
    }
    throw new Error('Model response did not contain valid JSON');
  }
}

function normalizeVerdict(raw) {
  const verdict = ['pass', 'warn', 'fail'].includes(raw?.verdict) ? raw.verdict : 'warn';
  const scoreNum = Number(raw?.score);
  const score = Number.isFinite(scoreNum) ? Math.max(1, Math.min(10, Math.round(scoreNum))) : 5;
  const issues = Array.isArray(raw?.issues)
    ? raw.issues.map((it) => ({
        severity: ['P0', 'P1', 'P2', 'P3'].includes(it?.severity) ? it.severity : 'P2',
        category: String(it?.category || 'other'),
        description: String(it?.description || ''),
        region: String(it?.region || 'unspecified'),
      }))
    : [];
  return { verdict, score, issues };
}

async function callVisionApi({ baseUrl, model, authToken, frame }) {
  const buf = fs.readFileSync(frame.path);
  const b64 = buf.toString('base64');
  const endpoint = baseUrl.replace(/\/+$/, '') + '/chat/completions';

  const headers = { 'content-type': 'application/json' };
  if (authToken) {
    headers.authorization = `Bearer ${authToken}`;
  }

  const body = {
    model,
    temperature: 0,
    messages: [
      { role: 'system', content: VISION_SYSTEM_PROMPT },
      {
        role: 'user',
        content: [
          {
            type: 'text',
            text: `Audit screenshot "${frame.label}" (${frame.ihdr.width}x${frame.ihdr.height}, ${frame.bytes} bytes). Return strict JSON.`,
          },
          {
            type: 'image_url',
            image_url: { url: `data:image/png;base64,${b64}` },
          },
        ],
      },
    ],
  };

  const res = await fetch(endpoint, {
    method: 'POST',
    headers,
    body: JSON.stringify(body),
  });

  if (!res.ok) {
    const errText = await res.text().catch(() => '');
    throw new Error(`Vision API HTTP ${res.status}: ${errText.slice(0, 240)}`);
  }

  const payload = await res.json();
  const content = payload?.choices?.[0]?.message?.content;
  if (!content) throw new Error('Vision API returned empty message content');
  return normalizeVerdict(extractJsonObject(content));
}

async function runWithConcurrency(items, limit, worker) {
  const results = new Array(items.length);
  let nextIdx = 0;

  const runners = Array.from({ length: Math.min(limit, items.length) }, async () => {
    while (true) {
      const idx = nextIdx++;
      if (idx >= items.length) break;
      results[idx] = await worker(items[idx], idx);
    }
  });

  await Promise.all(runners);
  return results;
}

function writeReviewBundle({ outDir, opts, analysis, truncatedCount }) {
  fs.mkdirSync(outDir, { recursive: true });
  const uniqueFrames = analysis.frames.filter((f) => !f.duplicateOf);
  const limitedFrames = Number.isFinite(opts.maxImages)
    ? uniqueFrames.slice(0, opts.maxImages)
    : uniqueFrames;
  const anomalyFrames = analysis.frames.filter((f) => f.anomalies.length > 0);

  const bundleJson = {
    mode: 'prepare-bundle',
    generatedAt: new Date().toISOString(),
    rubricVersion: RUBRIC_VERSION,
    rubricDimensions: VISUAL_RUBRIC_DIMENSIONS,
    totalScanned: analysis.frames.length,
    uniqueFrames: analysis.uniqueCount,
    duplicateFramesSkipped: analysis.duplicateCount,
    truncatedByMaxImages: truncatedCount,
    automaticAnomalyCount: anomalyFrames.length,
    frames: limitedFrames.map((f) => ({
      label: f.label,
      path: f.path,
      fileUrl: `file://${f.path}`,
      bytes: f.bytes,
      width: f.ihdr.width,
      height: f.ihdr.height,
      validPng: f.ihdr.valid,
      sha256: f.sha256,
      anomalies: f.anomalies,
    })),
    duplicates: analysis.frames
      .filter((f) => f.duplicateOf)
      .map((f) => ({ label: f.label, path: f.path, duplicateOf: f.duplicateOf, sha256: f.sha256 })),
  };

  const jsonPath = path.join(outDir, 'VISION_REVIEW_BUNDLE.json');
  fs.writeFileSync(jsonPath, JSON.stringify(bundleJson, null, 2) + '\n', 'utf8');

  const md = [];
  md.push('# Vision Review Bundle');
  md.push('');
  md.push(`- Generated: ${bundleJson.generatedAt}`);
  md.push(`- Rubric version: \`${RUBRIC_VERSION}\``);
  md.push(`- Total PNGs scanned: **${analysis.frames.length}**`);
  md.push(`- Unique frames: **${analysis.uniqueCount}** (${analysis.duplicateCount} duplicates deduplicated by SHA-256)`);
  md.push(`- Automatic anomalies flagged: **${anomalyFrames.length}**`);
  md.push('');
  md.push('## Visual Rubric Checklist');
  md.push('');
  for (const dim of VISUAL_RUBRIC_DIMENSIONS) {
    md.push(`- [ ] \`${dim}\``);
  }
  md.push('');
  md.push('## Unique Screenshots to Inspect');
  md.push('');
  md.push('| Frame | Resolution | Size | SHA-256 (12) | Anomalies |');
  md.push('| --- | --- | ---: | --- | --- |');
  for (const f of limitedFrames) {
    const resStr = f.ihdr.valid ? `${f.ihdr.width}×${f.ihdr.height}` : 'INVALID';
    const hashShort = f.sha256 ? f.sha256.slice(0, 12) : '—';
    const anom = f.anomalies.length > 0 ? f.anomalies.join(', ') : 'ok';
    md.push(`| [${f.label}](file://${f.path}) | ${resStr} | ${f.bytes} B | \`${hashShort}\` | ${anom} |`);
  }
  if (anomalyFrames.length > 0) {
    md.push('');
    md.push('## Automatic Anomalies');
    md.push('');
    for (const f of anomalyFrames) {
      md.push(`- [${f.label}](file://${f.path}): \`${f.anomalies.join(', ')}\` (${f.bytes} B)`);
    }
  }
  md.push('');

  const mdPath = path.join(outDir, 'VISION_REVIEW_BUNDLE.md');
  fs.writeFileSync(mdPath, md.join('\n'), 'utf8');

  const hasCorrupt = anomalyFrames.some((f) =>
    f.anomalies.some((a) => a === 'zero_byte_png' || a.startsWith('corrupt_png:') || a === 'missing_file'),
  );

  return { jsonPath, mdPath, anomalyCount: anomalyFrames.length, hasCorrupt };
}

function writeLiveAuditReport({ outDir, model, analysis, results, cacheHits, apiCalls, errors }) {
  fs.mkdirSync(outDir, { recursive: true });
  const p0p1Issues = [];
  for (const r of results) {
    for (const issue of r.verdict.issues) {
      if (issue.severity === 'P0' || issue.severity === 'P1') {
        p0p1Issues.push({ frame: r.frame.label, path: r.frame.path, ...issue });
      }
    }
  }

  const counts = { pass: 0, warn: 0, fail: 0 };
  for (const r of results) {
    counts[r.verdict.verdict] = (counts[r.verdict.verdict] || 0) + 1;
  }

  const reportJson = {
    mode: 'live-vision-api',
    generatedAt: new Date().toISOString(),
    rubricVersion: RUBRIC_VERSION,
    model,
    totalScanned: analysis.frames.length,
    uniqueFrames: analysis.uniqueCount,
    duplicateFramesSkipped: analysis.duplicateCount,
    cacheHits,
    apiCalls,
    errorCount: errors.length,
    verdictCounts: counts,
    p0p1Count: p0p1Issues.length,
    results: results.map((r) => ({
      label: r.frame.label,
      path: r.frame.path,
      sha256: r.frame.sha256,
      width: r.frame.ihdr.width,
      height: r.frame.ihdr.height,
      cached: r.cached,
      ...r.verdict,
    })),
    errors,
  };

  const jsonPath = path.join(outDir, 'VISION_AUDIT_REPORT.json');
  fs.writeFileSync(jsonPath, JSON.stringify(reportJson, null, 2) + '\n', 'utf8');

  const md = [];
  md.push('# Vision Audit Report');
  md.push('');
  md.push(`- Generated: ${reportJson.generatedAt}`);
  md.push(`- Model: \`${model}\` (rubric \`${RUBRIC_VERSION}\`)`);
  md.push(`- Scanned: **${analysis.frames.length}** PNGs (${analysis.uniqueCount} unique, ${analysis.duplicateCount} duplicates)`);
  md.push(`- Cache hits: **${cacheHits}** | API calls: **${apiCalls}** | Errors: **${errors.length}**`);
  md.push(`- Verdicts: **${counts.pass}** pass / **${counts.warn}** warn / **${counts.fail}** fail`);
  md.push(`- P0/P1 issues: **${p0p1Issues.length}**`);
  md.push('');
  md.push('| Frame | Verdict | Score | Issues | Source |');
  md.push('| --- | --- | ---: | ---: | --- |');
  for (const r of results) {
    md.push(
      `| [${r.frame.label}](file://${r.frame.path}) | ${r.verdict.verdict.toUpperCase()} | ${r.verdict.score}/10 | ${r.verdict.issues.length} | ${r.cached ? 'cache' : 'api'} |`,
    );
  }
  if (p0p1Issues.length > 0) {
    md.push('');
    md.push('## P0 / P1 Visual Issues');
    md.push('');
    for (const iss of p0p1Issues) {
      md.push(`- **${iss.severity}** \`${iss.category}\` in [${iss.frame}](file://${iss.path}) (${iss.region}): ${iss.description}`);
    }
  }
  if (errors.length > 0) {
    md.push('');
    md.push('## API Errors');
    md.push('');
    for (const err of errors) {
      md.push(`- \`${err.label}\`: ${err.message}`);
    }
  }
  md.push('');

  const mdPath = path.join(outDir, 'VISION_AUDIT_REPORT.md');
  fs.writeFileSync(mdPath, md.join('\n'), 'utf8');

  return { jsonPath, mdPath, p0p1Count: p0p1Issues.length };
}

async function main() {
  const opts = parseArgs(process.argv.slice(2));
  if (opts.help) {
    printHelp();
    return;
  }

  const imagePaths = collectImagePaths(opts);
  const analysis = analyzeFrames(imagePaths, opts.dir);
  const uniqueFrames = analysis.frames.filter((f) => !f.duplicateOf && f.exists);
  const targetFrames = Number.isFinite(opts.maxImages)
    ? uniqueFrames.slice(0, opts.maxImages)
    : uniqueFrames;
  const truncatedCount = Math.max(0, uniqueFrames.length - targetFrames.length);

  const baseUrl = process.env.VISION_BASE_URL || '';
  const model = process.env.VISION_MODEL || '';
  const useLiveApi = !opts.prepareBundle && Boolean(baseUrl && model);

  if (!useLiveApi) {
    const out = writeReviewBundle({ outDir: opts.outDir, opts, analysis, truncatedCount });
    console.log(
      `Prepared vision review bundle: ${analysis.uniqueCount} unique / ${analysis.frames.length} total PNGs ` +
        `(${analysis.duplicateCount} duplicates, ${out.anomalyCount} anomalies).`,
    );
    console.log(`  Markdown: ${out.mdPath}`);
    console.log(`  JSON:     ${out.jsonPath}`);
    if (opts.failOnP1 && out.hasCorrupt) {
      process.exitCode = 1;
    }
    return;
  }

  const authEnvName = process.env.VISION_AUTH_ENV || 'OPENAI_API_KEY';
  const authToken = process.env[authEnvName] || '';
  const cache = loadCache(opts.cachePath);

  let cacheHits = 0;
  let apiCalls = 0;
  const errors = [];
  const results = [];

  await runWithConcurrency(targetFrames, opts.concurrency, async (frame) => {
    const cacheKey = computeCacheKey(frame.sha256);
    if (cache.entries[cacheKey]) {
      cacheHits++;
      results.push({ frame, cached: true, verdict: cache.entries[cacheKey] });
      return;
    }

    if (!frame.ihdr.valid || frame.bytes === 0) {
      const verdict = {
        verdict: 'fail',
        score: 1,
        issues: [
          {
            severity: 'P0',
            category: 'broken_or_blank_images',
            description: `Invalid PNG (${frame.anomalies.join(', ')})`,
            region: 'full_frame',
          },
        ],
      };
      results.push({ frame, cached: false, verdict });
      return;
    }

    try {
      apiCalls++;
      const verdict = await callVisionApi({ baseUrl, model, authToken, frame });
      cache.entries[cacheKey] = verdict;
      results.push({ frame, cached: false, verdict });
    } catch (err) {
      errors.push({ label: frame.label, message: err instanceof Error ? err.message : String(err) });
    }
  });

  saveCache(opts.cachePath, cache);
  const out = writeLiveAuditReport({ outDir: opts.outDir, model, analysis, results, cacheHits, apiCalls, errors });
  console.log(
    `Vision audit complete: ${results.length} frames (${cacheHits} cached, ${apiCalls} API calls, ${out.p0p1Count} P0/P1 issues, ${errors.length} errors).`,
  );
  console.log(`  Markdown: ${out.mdPath}`);
  console.log(`  JSON:     ${out.jsonPath}`);

  if (opts.failOnP1 && out.p0p1Count > 0) {
    process.exitCode = 1;
  }
}

main().catch((err) => {
  console.error(`vision-audit error: ${err instanceof Error ? err.message : String(err)}`);
  process.exitCode = 2;
});
