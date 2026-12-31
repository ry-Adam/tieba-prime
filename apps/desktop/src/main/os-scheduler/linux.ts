import os from 'node:os';
import path from 'node:path';
import type { ScheduledWakeupStatus } from '../../shared/types';
import {
  assertSafeSchedulerPath,
  isEphemeralRuntimePath,
  isNotFoundStderr,
  normalizeWakeupIntervalMinutes,
} from './common';
import {
  SYSTEMD_SERVICE_UNIT,
  SYSTEMD_TIMER_UNIT,
  type LinuxSystemdUnits,
  type SchedulerExecRunner,
  type SchedulerFsAdapter,
  type SchedulerTargetParams,
} from './types';

/**
 * Escapes a single argument for systemd ExecStart= using double quotes.
 * Percent signs are doubled so systemd specifier expansion cannot mutate paths.
 */
export function escapeSystemdArg(arg: string): string {
  const safe = assertSafeSchedulerPath(arg, '路径参数');
  const escaped = safe
    .replace(/\\/g, '\\\\')
    .replace(/"/g, '\\"')
    .replace(/%/g, '%%')
    .replace(/\$/g, '$$$$');
  return `"${escaped}"`;
}

export function buildLinuxSystemdUnits(
  params: SchedulerTargetParams,
): LinuxSystemdUnits {
  const binaryPath = assertSafeSchedulerPath(params.binaryPath, '核心程序路径');
  const dataDir = assertSafeSchedulerPath(params.dataDir, '数据目录路径');
  const interval = normalizeWakeupIntervalMinutes(params.intervalMinutes);
  const homeDir = assertSafeSchedulerPath(params.homeDir ?? os.homedir(), '用户目录');
  const unitDir = path.posix.join(homeDir.replace(/\\/g, '/'), '.config', 'systemd', 'user');
  const servicePath = path.posix.join(unitDir, SYSTEMD_SERVICE_UNIT);
  const timerPath = path.posix.join(unitDir, SYSTEMD_TIMER_UNIT);

  const execStart = [
    escapeSystemdArg(binaryPath),
    '--run-due-once',
    '--data-dir',
    escapeSystemdArg(dataDir),
  ].join(' ');

  const serviceContent = [
    '[Unit]',
    'Description=贴吧 Prime 到期任务静默巡检',
    '',
    '[Service]',
    'Type=oneshot',
    `ExecStart=${execStart}`,
    '',
  ].join('\n');

  const timerContent = [
    '[Unit]',
    'Description=贴吧 Prime 省电定时唤醒',
    '',
    '[Timer]',
    'OnActiveSec=1min',
    'OnStartupSec=2min',
    `OnUnitActiveSec=${interval}min`,
    `Unit=${SYSTEMD_SERVICE_UNIT}`,
    '',
    '[Install]',
    'WantedBy=timers.target',
    '',
  ].join('\n');

  return {
    serviceUnitName: SYSTEMD_SERVICE_UNIT,
    timerUnitName: SYSTEMD_TIMER_UNIT,
    unitDir,
    servicePath,
    timerPath,
    serviceContent,
    timerContent,
    enableArgs: ['--user', 'enable', '--now', SYSTEMD_TIMER_UNIT],
    disableArgs: ['--user', 'disable', '--now', SYSTEMD_TIMER_UNIT],
    statusArgs: ['--user', 'is-enabled', SYSTEMD_TIMER_UNIT],
  };
}

function parseSystemdIntervalMinutes(timerText: string, fallback: number): number {
  const match = timerText.match(/OnUnitActiveSec=(\d+)\s*(min|m|h|s)?/i);
  if (!match) return fallback;
  const amount = Number(match[1]);
  const unit = (match[2] ?? 'min').toLowerCase();
  if (!Number.isFinite(amount) || amount <= 0) return fallback;
  const minutes = unit === 'h' ? amount * 60 : unit === 's' ? Math.ceil(amount / 60) : amount;
  return normalizeWakeupIntervalMinutes(minutes, fallback);
}

function parseSystemdExecBinary(serviceText: string): string | null {
  const match = serviceText.match(/^ExecStart\s*=\s*(.+)$/m);
  if (!match) return null;
  const rhs = match[1].trim();
  if (!rhs) return null;
  if (rhs.startsWith('"')) {
    let out = '';
    for (let i = 1; i < rhs.length; i += 1) {
      const ch = rhs[i];
      if (ch === '\\' && i + 1 < rhs.length) {
        out += rhs[i + 1];
        i += 1;
      } else if (ch === '"') {
        break;
      } else if (ch === '%' && rhs[i + 1] === '%') {
        out += '%';
        i += 1;
      } else if (ch === '$' && rhs[i + 1] === '$') {
        out += '$';
        i += 1;
      } else {
        out += ch;
      }
    }
    return out || null;
  }
  return rhs.split(/\s+/)[0] || null;
}

export async function getLinuxWakeupStatus(params: {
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
  const units = buildLinuxSystemdUnits({
    binaryPath,
    dataDir,
    intervalMinutes: fallbackInterval,
    homeDir,
  });
  const res = await execRunner('systemctl', units.statusArgs);
  const registered = res.exitCode === 0 && res.stdout.trim() === 'enabled';
  let intervalMinutes = fallbackInterval;
  let targetBin: string | null = null;
  if (fsAdapter.existsSync(units.timerPath)) {
    try {
      intervalMinutes = parseSystemdIntervalMinutes(
        fsAdapter.readFileSync(units.timerPath, 'utf8'),
        fallbackInterval,
      );
    } catch {
      // Keep fallback interval if unit file cannot be read.
    }
  }
  if (fsAdapter.existsSync(units.servicePath)) {
    try {
      targetBin = parseSystemdExecBinary(
        fsAdapter.readFileSync(units.servicePath, 'utf8'),
      );
    } catch {
      targetBin = null;
    }
  }
  if (!registered) {
    return {
      ok: true,
      active: false,
      supported: true,
      platform: 'linux',
      enabled: false,
      intervalMinutes,
      mechanism: 'systemd-user',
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
    platform: 'linux',
    enabled: targetOk,
    intervalMinutes,
    mechanism: 'systemd-user',
    taskName,
    ...(targetOk
      ? {}
      : {
          message: '检测到已注册的定时任务程序路径失效，请重新开启或重装正式版',
        }),
  };
}

export async function configureLinuxWakeup(params: {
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
  const units = buildLinuxSystemdUnits(targetParams);
  if (dryRun) {
    return {
      ok: true,
      active: false,
      supported: true,
      platform: 'linux',
      enabled: Boolean(enabled),
      intervalMinutes: normalizedInterval,
      mechanism: 'systemd-user',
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
        platform: 'linux',
        enabled: false,
        intervalMinutes: normalizedInterval,
        mechanism: 'systemd-user',
        taskName,
        message: '未找到本地核心程序，无法开启定时唤醒',
      };
    }
    fsAdapter.mkdirSync(units.unitDir, { recursive: true });
    fsAdapter.writeFileSync(units.servicePath, units.serviceContent, 'utf8');
    fsAdapter.writeFileSync(units.timerPath, units.timerContent, 'utf8');
    await execRunner('systemctl', ['--user', 'daemon-reload']);
    const enableRes = await execRunner('systemctl', units.enableArgs);
    if (enableRes.exitCode !== 0) {
      return {
        ok: false,
        active: false,
        supported: true,
        platform: 'linux',
        enabled: false,
        intervalMinutes: normalizedInterval,
        mechanism: 'systemd-user',
        taskName,
        message: '开启系统定时任务失败，请确认当前桌面会话支持后台定时',
      };
    }
    return {
      ok: true,
      active: true,
      supported: true,
      platform: 'linux',
      enabled: true,
      intervalMinutes: normalizedInterval,
      mechanism: 'systemd-user',
      taskName,
      message: `已开启省电定时唤醒，每 ${normalizedInterval} 分钟静默检查到期任务（登录后生效）`,
    };
  }

  // Disable path (R3-03): never report ok:true or unlink unit files when disable fails.
  const disableRes = await execRunner('systemctl', units.disableArgs);
  if (disableRes.exitCode !== 0) {
    const checkRes = await execRunner('systemctl', units.statusArgs);
    const stillEnabled = checkRes.exitCode === 0 && checkRes.stdout.trim() === 'enabled';
    const absent =
      !fsAdapter.existsSync(units.timerPath) &&
      !fsAdapter.existsSync(units.servicePath) &&
      isNotFoundStderr(disableRes.stderr, disableRes.stdout);
    if (stillEnabled || !absent) {
      return {
        ok: false,
        active: stillEnabled,
        supported: true,
        platform: 'linux',
        enabled: stillEnabled,
        intervalMinutes: normalizedInterval,
        mechanism: 'systemd-user',
        taskName,
        message: '关闭系统定时任务失败，原任务仍可能继续运行，请检查桌面会话权限后重试',
      };
    }
  }
  if (fsAdapter.existsSync(units.timerPath)) {
    fsAdapter.unlinkSync(units.timerPath);
  }
  if (fsAdapter.existsSync(units.servicePath)) {
    fsAdapter.unlinkSync(units.servicePath);
  }
  await execRunner('systemctl', ['--user', 'daemon-reload']);
  return {
    ok: true,
    active: false,
    supported: true,
    platform: 'linux',
    enabled: false,
    intervalMinutes: normalizedInterval,
    mechanism: 'systemd-user',
    taskName,
    message: '已关闭省电定时唤醒',
  };
}
