import crypto from 'node:crypto';
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import type {
  DesktopEvent,
  UpdateDownloadRequest,
  UpdateDownloadResult,
  UpdateProgressPhase,
} from '../shared/types';

export const ALLOWED_RELEASE_REPO_PREFIX = '/ry-Adam/tieba-prime';
export const DEFAULT_UPDATE_TIMEOUT_MS = 120_000;
export const MAX_UPDATE_REDIRECTS = 5;
export const MAX_UPDATE_BYTES = 512 * 1024 * 1024; // 512 MiB
const MAX_CHECKSUMS_BYTES = 1 * 1024 * 1024; // 1 MiB
const CHECKSUM_TIMEOUT_MS = 20_000;

const ALLOWED_ASSET_HOSTS = new Set<string>([
  'objects.githubusercontent.com',
  'release-assets.githubusercontent.com',
]);

function isPrivateOrLoopbackIp(host: string): boolean {
  const bare = host.startsWith('[') && host.endsWith(']') ? host.slice(1, -1) : host;
  const family = net.isIP(bare);
  if (family === 4) {
    const parts = bare.split('.').map((p) => Number.parseInt(p, 10));
    if (parts.length !== 4 || parts.some((n) => Number.isNaN(n))) {
      return true;
    }
    const [a, b] = parts;
    if (a === 10 || a === 127 || a === 0) return true;
    if (a === 169 && b === 254) return true;
    if (a === 172 && b >= 16 && b <= 31) return true;
    if (a === 192 && b === 168) return true;
    if (a === 100 && b >= 64 && b <= 127) return true;
    return false;
  }
  if (family === 6) {
    const lower = bare.toLowerCase();
    if (lower === '::1' || lower === '::') return true;
    if (lower.startsWith('fc') || lower.startsWith('fd')) return true;
    if (lower.startsWith('fe80:')) return true;
    if (lower.startsWith('::ffff:')) {
      return isPrivateOrLoopbackIp(lower.slice('::ffff:'.length));
    }
    return false;
  }
  return false;
}

function assertSafeHttpsUrl(raw: string, label: string): URL {
  const trimmed = raw.trim();
  if (!trimmed) {
    throw new Error(`${label}不能为空`);
  }
  if (/[\s\u0000-\u001f\u007f]/.test(trimmed)) {
    throw new Error(`${label}包含非法空白或控制字符`);
  }
  let parsed: URL;
  try {
    parsed = new URL(trimmed);
  } catch {
    throw new Error(`${label}格式无效`);
  }
  if (parsed.protocol !== 'https:') {
    throw new Error(`${label}仅支持 HTTPS 协议`);
  }
  if (parsed.username || parsed.password) {
    throw new Error(`${label}不允许包含账号密码信息`);
  }
  const host = parsed.hostname.toLowerCase();
  if (
    !host ||
    host === 'localhost' ||
    host.endsWith('.localhost') ||
    host.endsWith('.local') ||
    isPrivateOrLoopbackIp(host)
  ) {
    throw new Error(`${label}不允许访问本地或内网地址`);
  }
  return parsed;
}

export function validateUpdateReleaseUrl(url: string): URL {
  const parsed = assertSafeHttpsUrl(url, '发布页地址');
  const host = parsed.hostname.toLowerCase();
  if (host !== 'github.com') {
    throw new Error('仅允许打开 ry-Adam/tieba-prime 的 GitHub 发布页');
  }
  const p = parsed.pathname;
  if (p !== ALLOWED_RELEASE_REPO_PREFIX && !p.startsWith(`${ALLOWED_RELEASE_REPO_PREFIX}/`)) {
    throw new Error('仅允许打开 ry-Adam/tieba-prime 仓库链接');
  }
  return parsed;
}

export function validateUpdateDownloadUrl(
  url: string,
  mirrorPrefix?: string | null,
): URL {
  const parsed = assertSafeHttpsUrl(url, '下载地址');
  const host = parsed.hostname.toLowerCase();

  if (
    host === 'github.com' &&
    parsed.pathname.startsWith(`${ALLOWED_RELEASE_REPO_PREFIX}/`)
  ) {
    return parsed;
  }
  if (ALLOWED_ASSET_HOSTS.has(host)) {
    return parsed;
  }

  const trimmedMirror = typeof mirrorPrefix === 'string' ? mirrorPrefix.trim() : '';
  if (trimmedMirror) {
    const mirrorUrl = assertSafeHttpsUrl(trimmedMirror, '镜像前缀');
    const normalizedMirror = mirrorUrl.href.replace(/\/+$/, '');
    if (
      parsed.origin === mirrorUrl.origin &&
      parsed.href.startsWith(`${normalizedMirror}/`)
    ) {
      return parsed;
    }
  }

  throw new Error('下载地址不在允许的发布来源白名单内');
}

export function sanitizeUpdateFileName(name: string): string {
  const raw = typeof name === 'string' ? name.trim() : '';
  if (!raw) {
    throw new Error('更新文件名不能为空');
  }
  // Handle both POSIX and Windows separators to block path traversal.
  const base = raw.split(/[\\/]/).pop() ?? '';
  if (!base || base === '.' || base === '..') {
    throw new Error('更新文件名非法');
  }
  const cleaned = base
    .replace(/[\u0000-\u001f\u007f]/g, '')
    .replace(/[^a-zA-Z0-9._-]/g, '_')
    .replace(/^\.+/, '');
  if (!cleaned || cleaned === '.' || cleaned === '..') {
    throw new Error('更新文件名非法');
  }
  return cleaned.slice(0, 180);
}

export function parseSha256Sums(content: string, assetName: string): string | null {
  const target = assetName.trim().split(/[\\/]/).pop()?.toLowerCase() ?? '';
  if (!target) {
    return null;
  }
  const lines = content.split(/\r?\n/);
  for (const line of lines) {
    const trimmed = line.trim();
    if (!trimmed || trimmed.startsWith('#')) {
      continue;
    }
    const match = /^([a-fA-F0-9]{64})\s+\*?(.+)$/.exec(trimmed);
    if (!match) {
      continue;
    }
    const [, hash, filePart] = match;
    const candidate = filePart.trim().split(/[\\/]/).pop()?.toLowerCase() ?? '';
    if (candidate === target) {
      return hash.toLowerCase();
    }
  }
  return null;
}

export function computeFileSha256(filePath: string): Promise<string> {
  return new Promise((resolve, reject) => {
    const hash = crypto.createHash('sha256');
    const stream = fs.createReadStream(filePath);
    stream.on('data', (chunk) => hash.update(chunk));
    stream.on('error', reject);
    stream.on('end', () => resolve(hash.digest('hex').toLowerCase()));
  });
}

export interface UpdateInstallerDeps {
  downloadsDir: string;
  platform?: NodeJS.Platform;
  timeoutMs?: number;
  maxBytes?: number;
  fetchImpl?: typeof fetch;
  emitProgress?: (event: Extract<DesktopEvent, { type: 'update-progress' }>) => void;
  openPath: (filePath: string) => Promise<string>;
  showItemInFolder: (filePath: string) => void;
}

function emit(
  deps: UpdateInstallerDeps,
  phase: UpdateProgressPhase,
  downloaded: number,
  total: number,
  message?: string,
): void {
  const percent =
    total > 0 ? Math.min(100, Math.max(0, Math.round((downloaded / total) * 100))) : 0;
  deps.emitProgress?.({
    type: 'update-progress',
    phase,
    downloaded,
    total,
    percent,
    ...(message ? { message } : {}),
  });
}

function removeFileQuietly(filePath: string): void {
  try {
    if (fs.existsSync(filePath)) {
      fs.unlinkSync(filePath);
    }
  } catch {
    // Best-effort cleanup on failure.
  }
}

function sha256HexEquals(a: string, b: string): boolean {
  if (a.length !== b.length) return false;
  return crypto.timingSafeEqual(Buffer.from(a, 'utf8'), Buffer.from(b, 'utf8'));
}

async function fetchWithValidatedRedirects(
  initialUrl: URL,
  fetchFn: typeof fetch,
  signal: AbortSignal,
  mirrorPrefix: string | null | undefined,
  label: string,
): Promise<Response> {
  let currentUrl = initialUrl;
  for (let hop = 0; hop <= MAX_UPDATE_REDIRECTS; hop += 1) {
    const resp = await fetchFn(currentUrl.href, {
      method: 'GET',
      redirect: 'manual',
      signal,
    });
    if (resp.status >= 300 && resp.status < 400) {
      resp.body?.cancel().catch(() => {});
      if (hop >= MAX_UPDATE_REDIRECTS) {
        throw new Error(`${label}重定向次数超过上限（最多 ${MAX_UPDATE_REDIRECTS} 次）`);
      }
      const location = resp.headers.get('location')?.trim();
      if (!location) {
        throw new Error(`${label}重定向缺少目标地址`);
      }
      let nextRaw: string;
      try {
        nextRaw = new URL(location, currentUrl).href;
      } catch {
        throw new Error(`${label}重定向地址无效`);
      }
      currentUrl = validateUpdateDownloadUrl(nextRaw, mirrorPrefix);
      continue;
    }
    return resp;
  }
  throw new Error(`${label}重定向次数超过上限（最多 ${MAX_UPDATE_REDIRECTS} 次）`);
}

function formatByteLimit(maxBytes: number): string {
  const mib = maxBytes / (1024 * 1024);
  if (mib >= 1 && Number.isInteger(mib)) {
    return `${mib} MiB`;
  }
  return `${maxBytes} 字节`;
}

export async function downloadAndInstallUpdate(
  opts: UpdateDownloadRequest,
  deps: UpdateInstallerDeps,
): Promise<UpdateDownloadResult> {
  const fetchFn = deps.fetchImpl ?? fetch;
  const timeoutMs = deps.timeoutMs ?? DEFAULT_UPDATE_TIMEOUT_MS;
  const maxBytes = deps.maxBytes ?? MAX_UPDATE_BYTES;
  const platform = deps.platform ?? process.platform;

  let downloadUrl: URL;
  let safeFileName: string;
  try {
    downloadUrl = validateUpdateDownloadUrl(opts.downloadUrl, opts.mirrorPrefix);
    safeFileName = sanitizeUpdateFileName(opts.fileName);
  } catch (err) {
    const message = err instanceof Error ? err.message : '更新参数校验失败';
    emit(deps, 'error', 0, 0, message);
    return { ok: false, error: message };
  }

  const rawChecksumsUrl = opts.checksumsUrl?.trim() ?? '';
  const rawExpectedAsset = opts.expectedAssetName?.trim() ?? '';
  if (!rawChecksumsUrl || !rawExpectedAsset) {
    const message =
      '缺少官方 SHA-256 校验清单信息，已拒绝自动执行安装包；请前往 GitHub Releases 页面手动验证下载。';
    emit(deps, 'error', 0, 0, message);
    return { ok: false, error: message };
  }

  let checksumsUrl: URL;
  try {
    checksumsUrl = validateUpdateDownloadUrl(rawChecksumsUrl, opts.mirrorPrefix);
  } catch (err) {
    const message = err instanceof Error ? err.message : '校验文件地址无效';
    emit(deps, 'error', 0, 0, message);
    return { ok: false, error: message };
  }

  fs.mkdirSync(deps.downloadsDir, { recursive: true });
  const destPath = path.join(deps.downloadsDir, safeFileName);
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), timeoutMs);

  let downloaded = 0;
  let total = 0;

  try {
    emit(deps, 'downloading', 0, 0, '正在连接更新服务器…');
    const resp = await fetchWithValidatedRedirects(
      downloadUrl,
      fetchFn,
      controller.signal,
      opts.mirrorPrefix,
      '安装包',
    );
    if (!resp.ok) {
      throw new Error(`下载更新失败（HTTP ${resp.status}）`);
    }
    const contentLengthHeader = resp.headers.get('content-length');
    total = contentLengthHeader ? Number.parseInt(contentLengthHeader, 10) || 0 : 0;
    if (total > maxBytes) {
      resp.body?.cancel().catch(() => {});
      throw new Error(`安装包体积超出安全上限（${formatByteLimit(maxBytes)}）`);
    }

    if (!resp.body) {
      throw new Error('更新服务器未返回有效文件内容');
    }

    const writer = fs.createWriteStream(destPath);
    const reader = resp.body.getReader();
    let lastEmit = 0;

    await new Promise<void>((resolve, reject) => {
      writer.on('error', reject);
      (async () => {
        try {
          while (true) {
            const { done, value } = await reader.read();
            if (done) {
              writer.end(() => resolve());
              return;
            }
            if (value && value.byteLength > 0) {
              downloaded += value.byteLength;
              if (downloaded > maxBytes) {
                reader.cancel().catch(() => {});
                writer.destroy();
                reject(new Error(`安装包体积超出安全上限（${formatByteLimit(maxBytes)}）`));
                return;
              }
              const ok = writer.write(value);
              if (!ok) {
                await new Promise<void>((r) => writer.once('drain', r));
              }
              const now = Date.now();
              if (now - lastEmit >= 120) {
                lastEmit = now;
                emit(deps, 'downloading', downloaded, total, '正在下载更新包…');
              }
            }
          }
        } catch (err) {
          writer.destroy();
          reject(err);
        }
      })();
    });

    emit(deps, 'downloading', downloaded, total || downloaded, '下载完成');
  } catch (err) {
    clearTimeout(timer);
    removeFileQuietly(destPath);
    const message =
      err instanceof Error && err.name === 'AbortError'
        ? '下载更新超时，请检查网络或配置镜像加速'
        : err instanceof Error
          ? err.message
          : '下载更新失败';
    emit(deps, 'error', downloaded, total, message);
    return { ok: false, error: message };
  } finally {
    clearTimeout(timer);
  }

  let verified = false;
  emit(deps, 'verifying', downloaded, total || downloaded, '正在校验安装包完整性…');
  const csController = new AbortController();
  const csTimer = setTimeout(() => csController.abort(), CHECKSUM_TIMEOUT_MS);
  try {
    const csResp = await fetchWithValidatedRedirects(
      checksumsUrl,
      fetchFn,
      csController.signal,
      opts.mirrorPrefix,
      '校验清单',
    );
    if (!csResp.ok) {
      throw new Error(`下载校验清单失败（HTTP ${csResp.status}）`);
    }
    const csLength = Number.parseInt(csResp.headers.get('content-length') ?? '', 10) || 0;
    if (csLength > MAX_CHECKSUMS_BYTES) {
      csResp.body?.cancel().catch(() => {});
      throw new Error('校验清单体积异常，已拒绝执行；请前往 GitHub Releases 页面手动验证下载。');
    }
    const csText = await csResp.text();
    if (Buffer.byteLength(csText, 'utf8') > MAX_CHECKSUMS_BYTES) {
      throw new Error('校验清单体积异常，已拒绝执行；请前往 GitHub Releases 页面手动验证下载。');
    }
    const expectedHash = parseSha256Sums(csText, rawExpectedAsset);
    if (!expectedHash) {
      throw new Error(
        '校验清单中未找到对应安装包哈希，已拒绝执行；请前往 GitHub Releases 页面手动验证下载。',
      );
    }
    const actualHash = await computeFileSha256(destPath);
    if (!sha256HexEquals(actualHash, expectedHash)) {
      removeFileQuietly(destPath);
      throw new Error(
        '安装包 SHA-256 校验不匹配，已自动删除文件；请前往 GitHub Releases 页面手动验证下载。',
      );
    }
    verified = true;
  } catch (err) {
    removeFileQuietly(destPath);
    const message = err instanceof Error ? err.message : '安装包完整性校验失败';
    emit(deps, 'error', downloaded, total || downloaded, message);
    return { ok: false, error: message };
  } finally {
    clearTimeout(csTimer);
  }

  emit(deps, 'launching', downloaded, total || downloaded, '正在打开安装包…');
  const lower = safeFileName.toLowerCase();
  if (
    (platform === 'win32' && lower.endsWith('.exe')) ||
    (platform === 'darwin' && lower.endsWith('.dmg'))
  ) {
    const openErr = await deps.openPath(destPath);
    if (openErr) {
      emit(deps, 'error', downloaded, total || downloaded, openErr);
      return { ok: false, filePath: destPath, verified, error: openErr };
    }
  } else {
    deps.showItemInFolder(destPath);
  }

  emit(deps, 'done', downloaded, total || downloaded, '更新包已就绪');
  return { ok: true, filePath: destPath, verified };
}
