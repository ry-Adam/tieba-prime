import os from 'node:os';
import path from 'node:path';
import type { ScheduledWakeupStatus } from '../../shared/types';
import {
  assertSafeSchedulerPath,
  escapeXml,
  isEphemeralRuntimePath,
  isNotFoundStderr,
  normalizeWakeupIntervalMinutes,
  unescapeXml,
} from './common';
import {
  LAUNCHD_LABEL,
  LAUNCHD_PLIST_FILENAME,
  type MacLaunchdPlist,
  type SchedulerExecResult,
  type SchedulerExecRunner,
  type SchedulerFsAdapter,
  type SchedulerTargetParams,
} from './types';

export function buildMacLaunchdPlist(
  params: SchedulerTargetParams,
): MacLaunchdPlist {
  const binaryPath = assertSafeSchedulerPath(params.binaryPath, '核心程序路径');
  const dataDir = assertSafeSchedulerPath(params.dataDir, '数据目录路径');
  const interval = normalizeWakeupIntervalMinutes(params.intervalMinutes);
  const homeDir = assertSafeSchedulerPath(params.homeDir ?? os.homedir(), '用户目录');
  const plistPath = path.posix.join(
    homeDir.replace(/\\/g, '/'),
    'Library',
    'LaunchAgents',
    LAUNCHD_PLIST_FILENAME,
  );
  const intervalSeconds = interval * 60;

  const plistContent = [
    '<?xml version="1.0" encoding="UTF-8"?>',
    '<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">',
    '<plist version="1.0">',
    '<dict>',
    '  <key>Label</key>',
    `  <string>${escapeXml(LAUNCHD_LABEL)}</string>`,
    '  <key>ProgramArguments</key>',
    '  <array>',
    `    <string>${escapeXml(binaryPath)}</string>`,
    '    <string>--run-due-once</string>',
    '    <string>--data-dir</string>',
    `    <string>${escapeXml(dataDir)}</string>`,
    '  </array>',
    '  <key>StartInterval</key>',
    `  <integer>${intervalSeconds}</integer>`,
    '  <key>RunAtLoad</key>',
    '  <false/>',
    '</dict>',
    '</plist>',
    '',
  ].join('\n');

  return {
    label: LAUNCHD_LABEL,
    plistPath,
    plistContent,
    loadArgs: ['load', '-w', plistPath],
    unloadArgs: ['unload', '-w', plistPath],
    statusArgs: ['list', LAUNCHD_LABEL],
  };
}

function parseLaunchdIntervalMinutes(plistText: string, fallback: number): number {
  const match = plistText.match(/<key>StartInterval<\/key>\s*<integer>(\d+)<\/integer>/i);
  if (!match) return fallback;
  const seconds = Number(match[1]);
  if (!Number.isFinite(seconds) || seconds <= 0) return fallback;
  return normalizeWakeupIntervalMinutes(Math.round(seconds / 60), fallback);
}

function parseLaunchdBinary(plistText: string): string | null {
  const match = plistText.match(
    /<key>ProgramArguments<\/key>\s*<array>\s*<string>([\s\S]*?)<\/string>/i,
  );
  if (!match) return null;
  const value = unescapeXml(match[1].trim());
  return value || null;
}

export async function getMacWakeupStatus(params: {
  binaryPath: string;
  dataDir: string;
  homeDir: string;
  fallbackInterval: number;
  env: NodeJS.ProcessEnv;
  execRunner: SchedulerExecRunner;
  fsAdapter: SchedulerFsAdapter;
  taskName: string;
}): Promise<ScheduledWakeupStatus> {
  const { binaryPath, dataDir, homeDir, fallbackInterval, env, execRunner, fsAdapter, taskName } =
    params;
  const launchd = buildMacLaunchdPlist({
    binaryPath,
    dataDir,
    intervalMinutes: fallbackInterval,
    homeDir,
  });
  const res = await execRunner('launchctl', launchd.statusArgs);
  let intervalMinutes = fallbackInterval;
  let targetBin: string | null = null;
  if (fsAdapter.existsSync(launchd.plistPath)) {
    try {
      const plistText = fsAdapter.readFileSync(launchd.plistPath, 'utf8');
      intervalMinutes = parseLaunchdIntervalMinutes(plistText, fallbackInterval);
      targetBin = parseLaunchdBinary(plistText);
    } catch {
      // Keep fallback interval.
    }
  }
  const registered = res.exitCode === 0;
  if (!registered) {
    return {
      ok: true,
      active: false,
      supported: true,
      platform: 'darwin',
      enabled: false,
      intervalMinutes,
      mechanism: 'launchd',
      taskName,
    };
  }
  const targetOk =
    Boolean(targetBin) &&
    !isEphemeralRuntimePath(targetBin!, env) &&
    fsAdapter.existsSync(targetBin!);
  return {
    ok: targetOk,
    active: targetOk,
    supported: true,
    platform: 'darwin',
    enabled: targetOk,
    intervalMinutes,
    mechanism: 'launchd',
    taskName,
    ...(targetOk
      ? {}
      : {
          message: '检测到已注册的定时任务程序路径失效，请重新开启或重装正式版',
        }),
  };
}

export async function configureMacWakeup(params: {
  enabled: boolean;
  dryRun: boolean;
  normalizedInterval: number;
  targetParams: SchedulerTargetParams;
  execRunner: SchedulerExecRunner;
  fsAdapter: SchedulerFsAdapter;
  taskName: string;
}): Promise<ScheduledWakeupStatus> {
  const { enabled, dryRun, normalizedInterval, targetParams, execRunner, fsAdapter, taskName } =
    params;
  const launchd = buildMacLaunchdPlist(targetParams);
  if (dryRun) {
    return {
      ok: true,
      active: false,
      supported: true,
      platform: 'darwin',
      enabled: Boolean(enabled),
      intervalMinutes: normalizedInterval,
      mechanism: 'launchd',
      taskName,
      dryRun: true,
      message: enabled
        ? `已模拟开启省电定时唤醒（每 ${normalizedInterval} 分钟）`
        : '已模拟关闭省电定时唤醒',
    };
  }

  if (enabled) {
    if (!fsAdapter.existsSync(targetParams.binaryPath)) {
      return {
        ok: false,
        active: false,
        supported: true,
        platform: 'darwin',
        enabled: false,
        intervalMinutes: normalizedInterval,
        mechanism: 'launchd',
        taskName,
        message: '未找到本地核心程序，无法开启定时唤醒',
      };
    }
    const rollbackPlist = () => {
      if (fsAdapter.existsSync(launchd.plistPath)) {
        try {
          fsAdapter.unlinkSync(launchd.plistPath);
        } catch {
          // Best-effort rollback so launchd does not auto-start a disabled job on next login.
        }
      }
    };
    fsAdapter.mkdirSync(path.posix.dirname(launchd.plistPath), { recursive: true });
    fsAdapter.writeFileSync(launchd.plistPath, launchd.plistContent, 'utf8');
    let loadRes: SchedulerExecResult;
    try {
      await execRunner('launchctl', launchd.unloadArgs);
      loadRes = await execRunner('launchctl', launchd.loadArgs);
    } catch {
      rollbackPlist();
      return {
        ok: false,
        active: false,
        supported: true,
        platform: 'darwin',
        enabled: false,
        intervalMinutes: normalizedInterval,
        mechanism: 'launchd',
        taskName,
        message: '未能启用系统定时任务，已回滚配置，请稍后重试',
      };
    }
    if (loadRes.exitCode !== 0) {
      rollbackPlist();
      return {
        ok: false,
        active: false,
        supported: true,
        platform: 'darwin',
        enabled: false,
        intervalMinutes: normalizedInterval,
        mechanism: 'launchd',
        taskName,
        message: '未能启用系统定时任务，已回滚配置，请稍后重试',
      };
    }
    return {
      ok: true,
      active: true,
      supported: true,
      platform: 'darwin',
      enabled: true,
      intervalMinutes: normalizedInterval,
      mechanism: 'launchd',
      taskName,
      message: `已开启省电定时唤醒，每 ${normalizedInterval} 分钟静默检查到期任务`,
    };
  }

  // Disable path (R3-03)
  const unloadRes = await execRunner('launchctl', launchd.unloadArgs);
  if (unloadRes.exitCode !== 0) {
    const absent =
      !fsAdapter.existsSync(launchd.plistPath) &&
      isNotFoundStderr(unloadRes.stderr, unloadRes.stdout);
    if (!absent) {
      return {
        ok: false,
        active: true,
        supported: true,
        platform: 'darwin',
        enabled: true,
        intervalMinutes: normalizedInterval,
        mechanism: 'launchd',
        taskName,
        message: '未能关闭系统定时任务，原任务仍可能继续运行，请稍后重试',
      };
    }
  }
  if (fsAdapter.existsSync(launchd.plistPath)) {
    fsAdapter.unlinkSync(launchd.plistPath);
  }
  return {
    ok: true,
    active: false,
    supported: true,
    platform: 'darwin',
    enabled: false,
    intervalMinutes: normalizedInterval,
    mechanism: 'launchd',
    taskName,
    message: '已关闭省电定时唤醒',
  };
}
