import crypto from 'node:crypto';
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
  WINDOWS_TASK_NAME,
  type SchedulerExecResult,
  type SchedulerExecRunner,
  type SchedulerFsAdapter,
  type SchedulerTargetParams,
  type WindowsSchtasksCommands,
} from './types';

/**
 * Escapes a single argument for Windows command strings.
 */
export function quoteWindowsCommandArg(arg: string): string {
  const safe = assertSafeSchedulerPath(arg, '路径参数');
  if (!/[\s"]/.test(safe)) {
    return safe;
  }
  const escaped = safe
    .replace(/(\\*)"/g, '$1$1\\"')
    .replace(/(\\+)$/, '$1$1');
  return `"${escaped}"`;
}

export function buildWindowsTaskXml(params: SchedulerTargetParams): string {
  const binaryPath = assertSafeSchedulerPath(params.binaryPath, '核心程序路径');
  const dataDir = assertSafeSchedulerPath(params.dataDir, '数据目录路径');
  const interval = normalizeWakeupIntervalMinutes(params.intervalMinutes);
  const args = `--run-due-once --data-dir ${quoteWindowsCommandArg(dataDir)}`;

  return [
    '<?xml version="1.0" encoding="UTF-16"?>',
    '<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">',
    '  <RegistrationInfo>',
    '    <Description>贴吧 Prime 省电定时唤醒</Description>',
    '  </RegistrationInfo>',
    '  <Triggers>',
    '    <TimeTrigger>',
    '      <Repetition>',
    `        <Interval>PT${interval}M</Interval>`,
    '        <StopAtDurationEnd>false</StopAtDurationEnd>',
    '      </Repetition>',
    '      <StartBoundary>2026-01-01T00:00:00</StartBoundary>',
    '      <Enabled>true</Enabled>',
    '    </TimeTrigger>',
    '  </Triggers>',
    '  <Settings>',
    '    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>',
    '    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>',
    '    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>',
    '    <StartWhenAvailable>true</StartWhenAvailable>',
    '    <Hidden>true</Hidden>',
    '    <Enabled>true</Enabled>',
    '    <ExecutionTimeLimit>PT4M</ExecutionTimeLimit>',
    '  </Settings>',
    '  <Actions Context="Author">',
    '    <Exec>',
    `      <Command>${escapeXml(binaryPath)}</Command>`,
    `      <Arguments>${escapeXml(args)}</Arguments>`,
    '    </Exec>',
    '  </Actions>',
    '</Task>',
    '',
  ].join('\r\n');
}

export function buildWindowsSchtasksCommands(
  params: SchedulerTargetParams,
): WindowsSchtasksCommands {
  const binaryPath = assertSafeSchedulerPath(params.binaryPath, '核心程序路径');
  const dataDir = assertSafeSchedulerPath(params.dataDir, '数据目录路径');
  const interval = normalizeWakeupIntervalMinutes(params.intervalMinutes);
  const xmlPath =
    params.xmlPath ?? path.join(os.tmpdir(), `${WINDOWS_TASK_NAME}-${crypto.randomUUID()}.xml`);
  const xmlContent = buildWindowsTaskXml({ binaryPath, dataDir, intervalMinutes: interval });

  const commandLine = [
    quoteWindowsCommandArg(binaryPath),
    '--run-due-once',
    '--data-dir',
    quoteWindowsCommandArg(dataDir),
  ].join(' ');

  return {
    taskName: WINDOWS_TASK_NAME,
    xmlPath,
    xmlContent,
    commandLine,
    createArgs: ['/Create', '/TN', WINDOWS_TASK_NAME, '/XML', xmlPath, '/F'],
    deleteArgs: ['/Delete', '/F', '/TN', WINDOWS_TASK_NAME],
    queryArgs: ['/Query', '/TN', WINDOWS_TASK_NAME, '/XML'],
  };
}

function parseWindowsXmlBinary(xmlText: string): string | null {
  const match = xmlText.match(/<Command>([\s\S]*?)<\/Command>/i);
  if (!match) return null;
  const value = unescapeXml(match[1].trim());
  return value || null;
}

function parseWindowsXmlIntervalMinutes(xmlText: string, fallback: number): number {
  const match = xmlText.match(/<Interval>PT(\d+)M<\/Interval>/i);
  if (!match) return fallback;
  return normalizeWakeupIntervalMinutes(Number(match[1]), fallback);
}

function parseWindowsXmlEnabled(xmlText: string): boolean {
  const settingsMatch = xmlText.match(/<Settings>([\s\S]*?)<\/Settings>/i);
  const scope = settingsMatch ? settingsMatch[1] : xmlText;
  const enabledMatch = scope.match(/<Enabled>(true|false)<\/Enabled>/i);
  if (!enabledMatch) return true;
  return enabledMatch[1].toLowerCase() === 'true';
}

function targetEnabledMessage(
  taskEnabled: boolean,
  targetOk: boolean,
): { message?: string } {
  if (!taskEnabled || targetOk) {
    return {};
  }
  return {
    message: '检测到已注册的定时任务程序路径失效，请重新开启或重装正式版',
  };
}

export async function getWindowsWakeupStatus(params: {
  binaryPath: string;
  dataDir: string;
  fallbackInterval: number;
  env: NodeJS.ProcessEnv;
  execRunner: SchedulerExecRunner;
  fsAdapter: SchedulerFsAdapter;
  taskName: string;
}): Promise<ScheduledWakeupStatus> {
  const { binaryPath, dataDir, fallbackInterval, env, execRunner, fsAdapter, taskName } = params;
  const cmds = buildWindowsSchtasksCommands({
    binaryPath,
    dataDir,
    intervalMinutes: fallbackInterval,
  });
  const res = await execRunner('schtasks.exe', cmds.queryArgs);
  if (res.exitCode !== 0) {
    return {
      ok: true,
      active: false,
      supported: true,
      platform: 'win32',
      enabled: false,
      intervalMinutes: fallbackInterval,
      mechanism: 'schtasks',
      taskName,
    };
  }
  const hasXml = res.stdout.includes('<Task');
  const taskEnabled = hasXml ? parseWindowsXmlEnabled(res.stdout) : true;
  const intervalMinutes = hasXml
    ? parseWindowsXmlIntervalMinutes(res.stdout, fallbackInterval)
    : fallbackInterval;
  const targetBin = hasXml ? parseWindowsXmlBinary(res.stdout) : binaryPath;
  const targetOk =
    taskEnabled &&
    Boolean(targetBin) &&
    !isEphemeralRuntimePath(targetBin!, env) &&
    fsAdapter.existsSync(targetBin!);
  return {
    ok: targetOk || !taskEnabled,
    active: targetOk,
    supported: true,
    platform: 'win32',
    enabled: targetOk,
    intervalMinutes,
    mechanism: 'schtasks',
    taskName,
    ...targetEnabledMessage(taskEnabled, targetOk),
  };
}

export async function configureWindowsWakeup(params: {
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
  const cmds = buildWindowsSchtasksCommands(targetParams);
  if (dryRun) {
    return {
      ok: true,
      active: false,
      supported: true,
      platform: 'win32',
      enabled: Boolean(enabled),
      intervalMinutes: normalizedInterval,
      mechanism: 'schtasks',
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
        platform: 'win32',
        enabled: false,
        intervalMinutes: normalizedInterval,
        mechanism: 'schtasks',
        taskName,
        message: '未找到本地核心程序，无法开启定时唤醒',
      };
    }
    const tmpPrefix = path.join(os.tmpdir(), 'tieba-prime-task-');
    const tmpDir = fsAdapter.mkdtempSync
      ? fsAdapter.mkdtempSync(tmpPrefix)
      : path.join(os.tmpdir(), `tieba-prime-task-${crypto.randomUUID()}`);
    if (!fsAdapter.mkdtempSync) {
      fsAdapter.mkdirSync(tmpDir, { recursive: true, mode: 0o700 });
    }
    const uniqueXmlPath = path.join(tmpDir, `${WINDOWS_TASK_NAME}.xml`);
    const createCmds = buildWindowsSchtasksCommands({
      ...targetParams,
      xmlPath: uniqueXmlPath,
    });
    const xmlBuffer = Buffer.concat([
      Buffer.from([0xff, 0xfe]),
      Buffer.from(createCmds.xmlContent, 'utf16le'),
    ]);
    let res: SchedulerExecResult;
    try {
      fsAdapter.writeFileSync(uniqueXmlPath, xmlBuffer, { mode: 0o600, flag: 'wx' });
      res = await execRunner('schtasks.exe', createCmds.createArgs);
    } finally {
      if (fsAdapter.existsSync(uniqueXmlPath)) {
        try {
          fsAdapter.unlinkSync(uniqueXmlPath);
        } catch {
          // Best-effort temp XML cleanup.
        }
      }
      if (fsAdapter.rmSync) {
        try {
          fsAdapter.rmSync(tmpDir, { recursive: true, force: true });
        } catch {
          // Best-effort temp dir cleanup.
        }
      }
    }
    if (res.exitCode !== 0) {
      return {
        ok: false,
        active: false,
        supported: true,
        platform: 'win32',
        enabled: false,
        intervalMinutes: normalizedInterval,
        mechanism: 'schtasks',
        taskName,
        message: '未能创建系统定时任务，请检查当前账号权限',
      };
    }
    return {
      ok: true,
      active: true,
      supported: true,
      platform: 'win32',
      enabled: true,
      intervalMinutes: normalizedInterval,
      mechanism: 'schtasks',
      taskName,
      message: `已开启省电定时唤醒，每 ${normalizedInterval} 分钟静默检查到期任务`,
    };
  }

  // Disable path (R3-03)
  const delRes = await execRunner('schtasks.exe', cmds.deleteArgs);
  if (delRes.exitCode !== 0) {
    if (!isNotFoundStderr(delRes.stderr, delRes.stdout)) {
      return {
        ok: false,
        active: true,
        supported: true,
        platform: 'win32',
        enabled: true,
        intervalMinutes: normalizedInterval,
        mechanism: 'schtasks',
        taskName,
        message: '未能删除系统定时任务，原任务仍可能继续运行，请检查当前账号权限',
      };
    }
  }
  return {
    ok: true,
    active: false,
    supported: true,
    platform: 'win32',
    enabled: false,
    intervalMinutes: normalizedInterval,
    mechanism: 'schtasks',
    taskName,
    message: '已关闭省电定时唤醒',
  };
}
