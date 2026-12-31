import fs from 'node:fs';
import path from 'node:path';
import { app, dialog, screen, shell, type BrowserWindow } from 'electron';
import type {
  DesktopActionResult,
  DiagnosticExportResult,
} from '../../shared/types';
import type { CoreProcessManager } from '../core-process';
import {
  DiagnosticLogRingBuffer,
  buildDefaultDiagnosticFilename,
  buildDiagnosticBundle,
  formatDiagnosticExportSuccessMessage,
} from '../diagnostic-bundle';
import type { PatrolToggleResult } from '../tray-notify';

export function resolveRouteDeepLink(hashRoute: string): Record<string, unknown> | undefined {
  const normalized = hashRoute.trim();
  const safeHash =
    normalized === '' || normalized === '#' || normalized === '/' || normalized === '#/'
      ? '#/'
      : normalized.startsWith('#')
        ? normalized
        : `#${normalized}`;
  const deepLinkMap: Record<string, Record<string, unknown>> = {
    '#/': { kind: 'home' },
    '#/inbox': { kind: 'inbox' },
    '#/batch': { kind: 'loop_ban' },
    '#/settings': { kind: 'settings' },
  };
  return deepLinkMap[safeHash];
}

export async function fetchPatrolPausedFromCore(
  core: CoreProcessManager | null,
): Promise<boolean | null> {
  if (!core) return null;
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), 4_000);
  try {
    const res = await core.fetchCoreApi<{ paused?: boolean }>(
      '/api/patrol/status',
      { method: 'GET', signal: controller.signal },
    );
    if (res.ok && typeof res.data?.paused === 'boolean') {
      return res.data.paused;
    }
    return null;
  } catch {
    return null;
  } finally {
    clearTimeout(timer);
  }
}

export async function setPatrolPausedOnCore(
  core: CoreProcessManager | null,
  nextPaused: boolean,
): Promise<PatrolToggleResult> {
  if (!core) {
    return { ok: false, error: '本地服务尚未就绪，请稍后重试。' };
  }
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), 4_000);
  // routes/mod.rs mounts /api/patrol/pause -> system::pause_patrol (always pauses)
  // and /api/patrol/resume -> system::resume_patrol (resumes & wakes scheduler).
  // Include `{ paused }` in the JSON body so both handler signatures stay compatible.
  const endpoint = nextPaused ? '/api/patrol/pause' : '/api/patrol/resume';
  try {
    const res = await core.fetchCoreApi<{ paused?: boolean }>(endpoint, {
      method: 'POST',
      body: JSON.stringify({ paused: nextPaused }),
      signal: controller.signal,
    });
    if (!res.ok) {
      return {
        ok: false,
        error: controller.signal.aborted
          ? '本地服务响应超时，请稍后重试。'
          : res.error || '无法更新后台巡检状态，请稍后重试。',
      };
    }
    const serverPaused = res.data?.paused;
    if (typeof serverPaused === 'boolean' && serverPaused !== nextPaused) {
      return {
        ok: false,
        paused: serverPaused,
        error: '本地服务未应用巡检开关变更，请稍后重试。',
      };
    }
    return {
      ok: true,
      paused: typeof serverPaused === 'boolean' ? serverPaused : nextPaused,
    };
  } catch (error) {
    const message = error instanceof Error ? error.message : String(error);
    return {
      ok: false,
      error: controller.signal.aborted
        ? '本地服务响应超时，请稍后重试。'
        : message || '无法连接本地服务，请稍后重试。',
    };
  } finally {
    clearTimeout(timer);
  }
}

export async function exportDiagnosticsBundle(
  core: CoreProcessManager | null,
  mainWindow: BrowserWindow | null,
  diagnosticLogs: DiagnosticLogRingBuffer,
): Promise<DiagnosticExportResult> {
  const runtimeSecrets = core?.getRuntimeSecrets() ?? [];
  let health: Record<string, unknown> | null = null;
  if (core && core.getStatus() === 'ready') {
    try {
      const res = await core.fetchCoreApi<Record<string, unknown>>('/api/health', {
        method: 'GET',
      });
      if (res.ok && res.data && typeof res.data === 'object') {
        health = res.data;
      }
    } catch {
      // Health info is optional during diagnostics export.
    }
  }

  let scaleFactor = 1;
  try {
    const display =
      mainWindow && !mainWindow.isDestroyed()
        ? screen.getDisplayMatching(mainWindow.getBounds())
        : screen.getPrimaryDisplay();
    scaleFactor = display.scaleFactor;
  } catch {
    scaleFactor = 1;
  }

  const content = buildDiagnosticBundle({
    appVersion: app.getVersion(),
    platform: process.platform,
    arch: process.arch,
    electronVersion: process.versions.electron,
    nodeVersion: process.versions.node,
    scaleFactor,
    coreStatus: core?.getStatus() ?? 'stopped',
    failureCategory: core?.getLastFailure()?.category ?? null,
    health,
    logs: diagnosticLogs.getLines(),
    runtimeSecrets,
  });

  const defaultPath = path.join(
    app.getPath('desktop'),
    buildDefaultDiagnosticFilename(),
  );
  const parentWin = mainWindow && !mainWindow.isDestroyed() ? mainWindow : undefined;
  const saveOptions = {
    title: '导出脱敏诊断日志',
    defaultPath,
    filters: [{ name: '诊断日志', extensions: ['json'] }],
  };
  const dialogResult = parentWin
    ? await dialog.showSaveDialog(parentWin, saveOptions)
    : await dialog.showSaveDialog(saveOptions);

  if (dialogResult.canceled || !dialogResult.filePath) {
    return {
      ok: false,
      canceled: true,
      message: '已取消导出',
    };
  }

  try {
    const buf = Buffer.from(content, 'utf8');
    fs.writeFileSync(dialogResult.filePath, buf);
    return {
      ok: true,
      filePath: dialogResult.filePath,
      sizeBytes: buf.byteLength,
      message: formatDiagnosticExportSuccessMessage(dialogResult.filePath),
    };
  } catch {
    return {
      ok: false,
      message: '保存诊断日志失败，请换一个目录后重试。',
    };
  }
}

export async function openInstallDirectory(): Promise<DesktopActionResult> {
  const installDir = path.dirname(process.execPath);
  try {
    const err = await shell.openPath(installDir);
    if (err) {
      return { ok: false, error: '暂时无法打开安装目录。' };
    }
    return { ok: true };
  } catch {
    return { ok: false, error: '暂时无法打开安装目录。' };
  }
}

export async function openAntivirusFaq(baseDir: string): Promise<DesktopActionResult> {
  const candidates = [
    path.join(process.resourcesPath, 'docs', 'guides', 'windows-antivirus-faq.md'),
    path.join(process.resourcesPath, 'windows-antivirus-faq.md'),
    path.resolve(baseDir, '../../../../docs/guides/windows-antivirus-faq.md'),
  ];
  for (const candidate of candidates) {
    if (fs.existsSync(candidate)) {
      const err = await shell.openPath(candidate);
      if (!err) {
        return { ok: true };
      }
    }
  }
  try {
    await shell.openExternal(
      'https://github.com/ry-Adam/tieba-prime/blob/main/docs/guides/windows-antivirus-faq.md',
    );
    return { ok: true };
  } catch {
    return { ok: false, error: '暂时无法打开排查说明。' };
  }
}

export async function triggerSignCatchUpSilently(
  core: CoreProcessManager | null,
  diagnosticLogs: DiagnosticLogRingBuffer,
): Promise<void> {
  if (!core || core.getStatus() !== 'ready') return;
  try {
    const res = await core.fetchCoreApi('/api/sign/catch-up', {
      method: 'POST',
    });
    diagnosticLogs.push(
      'app',
      `wake sign catch-up ok=${res.ok}`,
      core.getRuntimeSecrets(),
    );
  } catch {
    diagnosticLogs.push('app', 'wake sign catch-up skipped');
  }
}
