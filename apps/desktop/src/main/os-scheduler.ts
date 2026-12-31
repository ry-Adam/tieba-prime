import os from 'node:os';
import path from 'node:path';
import type { ScheduledWakeupStatus } from '../shared/types';
import {
  assertSafeSchedulerPath,
  defaultExecRunner,
  defaultFsAdapter,
  escapeXml,
  getMechanismForPlatform,
  getScheduledWakeupCapability,
  getTaskNameForPlatform,
  isDryRun,
  isEphemeralRuntimePath,
  isTestOrFixtureSchedulerMode,
  normalizeWakeupIntervalMinutes,
  resolveDefaultBinaryPath,
} from './os-scheduler/common';
import {
  buildLinuxSystemdUnits,
  configureLinuxWakeup,
  escapeSystemdArg,
  getLinuxWakeupStatus,
} from './os-scheduler/linux';
import {
  buildMacLaunchdPlist,
  configureMacWakeup,
  getMacWakeupStatus,
} from './os-scheduler/macos';
import {
  DEFAULT_WAKEUP_INTERVAL_MINUTES,
  EPHEMERAL_UNSUPPORTED_MESSAGE,
  LAUNCHD_LABEL,
  LAUNCHD_PLIST_FILENAME,
  MAX_WAKEUP_INTERVAL_MINUTES,
  MIN_WAKEUP_INTERVAL_MINUTES,
  SYSTEMD_SERVICE_UNIT,
  SYSTEMD_TIMER_UNIT,
  WINDOWS_TASK_NAME,
  type LinuxSystemdUnits,
  type MacLaunchdPlist,
  type OsSchedulerOptions,
  type ScheduledWakeupCapability,
  type SchedulerExecResult,
  type SchedulerExecRunner,
  type SchedulerFsAdapter,
  type SchedulerTargetParams,
  type WindowsSchtasksCommands,
} from './os-scheduler/types';
import {
  buildWindowsSchtasksCommands,
  buildWindowsTaskXml,
  configureWindowsWakeup,
  getWindowsWakeupStatus,
  quoteWindowsCommandArg,
} from './os-scheduler/windows';

export {
  DEFAULT_WAKEUP_INTERVAL_MINUTES,
  EPHEMERAL_UNSUPPORTED_MESSAGE,
  LAUNCHD_LABEL,
  LAUNCHD_PLIST_FILENAME,
  MAX_WAKEUP_INTERVAL_MINUTES,
  MIN_WAKEUP_INTERVAL_MINUTES,
  SYSTEMD_SERVICE_UNIT,
  SYSTEMD_TIMER_UNIT,
  WINDOWS_TASK_NAME,
  assertSafeSchedulerPath,
  buildLinuxSystemdUnits,
  buildMacLaunchdPlist,
  buildWindowsSchtasksCommands,
  buildWindowsTaskXml,
  escapeSystemdArg,
  escapeXml,
  getMechanismForPlatform,
  getScheduledWakeupCapability,
  getTaskNameForPlatform,
  isEphemeralRuntimePath,
  isTestOrFixtureSchedulerMode,
  normalizeWakeupIntervalMinutes,
  quoteWindowsCommandArg,
  resolveDefaultBinaryPath,
};
export type {
  LinuxSystemdUnits,
  MacLaunchdPlist,
  OsSchedulerOptions,
  ScheduledWakeupCapability,
  SchedulerExecResult,
  SchedulerExecRunner,
  SchedulerFsAdapter,
  SchedulerTargetParams,
  WindowsSchtasksCommands,
};

export async function getScheduledWakeupStatus(
  options: OsSchedulerOptions = {},
): Promise<ScheduledWakeupStatus> {
  const platform = options.platform ?? process.platform;
  const env = options.env ?? process.env;
  const argv = options.argv ?? process.argv;
  const mechanism = getMechanismForPlatform(platform);
  const taskName = getTaskNameForPlatform(platform);
  const fallbackInterval = normalizeWakeupIntervalMinutes(
    options.defaultIntervalMinutes,
    DEFAULT_WAKEUP_INTERVAL_MINUTES,
  );
  const dryRun = isDryRun(options);

  if (mechanism === 'unsupported') {
    return {
      ok: false,
      active: false,
      supported: false,
      platform,
      enabled: false,
      intervalMinutes: fallbackInterval,
      mechanism,
      taskName,
      dryRun,
      message: '当前系统暂不支持自动定时唤醒',
    };
  }

  if (dryRun) {
    return {
      ok: true,
      active: false,
      supported: true,
      platform,
      enabled: false,
      intervalMinutes: fallbackInterval,
      mechanism,
      taskName,
      dryRun: true,
      message: '当前为演练模式，未改动系统定时任务',
    };
  }

  const execRunner = options.execRunner ?? defaultExecRunner;
  const fsAdapter = options.fsAdapter ?? defaultFsAdapter();
  const homeDir = options.homeDir ?? os.homedir();
  const binaryPath = options.binaryPath ?? resolveDefaultBinaryPath(platform, options);
  const dataDir = options.dataDir ?? path.join(homeDir, '.tieba-prime');
  const capability = getScheduledWakeupCapability({
    ...options,
    platform,
    binaryPath,
    env,
    argv,
  });

  if (!capability.supported) {
    return {
      ok: false,
      active: false,
      supported: false,
      platform,
      enabled: false,
      intervalMinutes: fallbackInterval,
      mechanism,
      taskName,
      message: capability.message ?? EPHEMERAL_UNSUPPORTED_MESSAGE,
    };
  }

  try {
    if (platform === 'linux') {
      return await getLinuxWakeupStatus({
        binaryPath,
        dataDir,
        homeDir,
        fallbackInterval,
        env,
        execRunner,
        fsAdapter,
        taskName,
      });
    }
    if (platform === 'win32') {
      return await getWindowsWakeupStatus({
        binaryPath,
        dataDir,
        fallbackInterval,
        env,
        execRunner,
        fsAdapter,
        taskName,
      });
    }
    return await getMacWakeupStatus({
      binaryPath,
      dataDir,
      homeDir,
      fallbackInterval,
      env,
      execRunner,
      fsAdapter,
      taskName,
    });
  } catch {
    return {
      ok: false,
      active: false,
      supported: true,
      platform,
      enabled: false,
      intervalMinutes: fallbackInterval,
      mechanism,
      taskName,
      message: '暂时无法读取系统定时任务状态',
    };
  }
}

export async function configureScheduledWakeup(
  enabled: boolean,
  intervalMinutes?: number,
  options: OsSchedulerOptions = {},
): Promise<ScheduledWakeupStatus> {
  const platform = options.platform ?? process.platform;
  const env = options.env ?? process.env;
  const argv = options.argv ?? process.argv;
  const mechanism = getMechanismForPlatform(platform);
  const taskName = getTaskNameForPlatform(platform);
  const normalizedInterval = normalizeWakeupIntervalMinutes(
    intervalMinutes,
    options.defaultIntervalMinutes ?? DEFAULT_WAKEUP_INTERVAL_MINUTES,
  );
  const dryRun = isDryRun(options);

  if (mechanism === 'unsupported') {
    return {
      ok: false,
      active: false,
      supported: false,
      platform,
      enabled: false,
      intervalMinutes: normalizedInterval,
      mechanism,
      taskName,
      dryRun,
      message: '当前系统暂不支持自动定时唤醒',
    };
  }

  const homeDir = options.homeDir ?? os.homedir();
  const binaryPath = options.binaryPath ?? resolveDefaultBinaryPath(platform, options);
  const dataDir = options.dataDir ?? path.join(homeDir, '.tieba-prime');
  const fsAdapter = options.fsAdapter ?? defaultFsAdapter();
  const execRunner = options.execRunner ?? defaultExecRunner;

  if (enabled) {
    const capability = getScheduledWakeupCapability({
      ...options,
      platform,
      binaryPath,
      env,
      argv,
    });
    if (!capability.supported) {
      return {
        ok: false,
        active: false,
        supported: false,
        platform,
        enabled: false,
        intervalMinutes: normalizedInterval,
        mechanism,
        taskName,
        dryRun,
        message: capability.message ?? EPHEMERAL_UNSUPPORTED_MESSAGE,
      };
    }
  }

  // Always validate inputs and build unit/command specs even in dry-run mode.
  const targetParams: SchedulerTargetParams = {
    binaryPath,
    dataDir,
    intervalMinutes: normalizedInterval,
    homeDir,
  };

  if (platform === 'linux') {
    return configureLinuxWakeup({
      enabled,
      dryRun,
      normalizedInterval,
      targetParams,
      execRunner,
      fsAdapter,
      taskName,
    });
  }
  if (platform === 'win32') {
    return configureWindowsWakeup({
      enabled,
      dryRun,
      normalizedInterval,
      targetParams,
      execRunner,
      fsAdapter,
      taskName,
    });
  }
  return configureMacWakeup({
    enabled,
    dryRun,
    normalizedInterval,
    targetParams,
    execRunner,
    fsAdapter,
    taskName,
  });
}
