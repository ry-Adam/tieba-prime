export const DEFAULT_WAKEUP_INTERVAL_MINUTES = 15;
export const MIN_WAKEUP_INTERVAL_MINUTES = 5;
export const MAX_WAKEUP_INTERVAL_MINUTES = 1_440;

export const SYSTEMD_SERVICE_UNIT = 'tieba-prime-due.service';
export const SYSTEMD_TIMER_UNIT = 'tieba-prime-due.timer';
export const WINDOWS_TASK_NAME = 'TiebaPrimeDueRunner';
export const LAUNCHD_LABEL = 'com.tiebaprime.duerunner';
export const LAUNCHD_PLIST_FILENAME = `${LAUNCHD_LABEL}.plist`;

export const EPHEMERAL_UNSUPPORTED_MESSAGE =
  '当前便携或临时运行模式不支持关闭后定时唤醒，请安装正式桌面版后再开启';

export interface SchedulerExecResult {
  exitCode: number;
  stdout: string;
  stderr: string;
}

export type SchedulerExecRunner = (
  command: string,
  args: readonly string[],
) => Promise<SchedulerExecResult>;

export interface SchedulerFsAdapter {
  existsSync(filePath: string): boolean;
  readFileSync(filePath: string, encoding: BufferEncoding): string;
  mkdirSync(dirPath: string, options?: { recursive?: boolean; mode?: number }): void;
  writeFileSync(
    filePath: string,
    content: string | Buffer,
    encoding?: BufferEncoding | { mode?: number; flag?: string; encoding?: BufferEncoding },
  ): void;
  unlinkSync(filePath: string): void;
  mkdtempSync?(prefix: string): string;
  rmSync?(targetPath: string, options?: { recursive?: boolean; force?: boolean }): void;
}

export interface SchedulerTargetParams {
  binaryPath: string;
  dataDir: string;
  intervalMinutes?: number;
  homeDir?: string;
  xmlPath?: string;
}

export interface LinuxSystemdUnits {
  serviceUnitName: string;
  timerUnitName: string;
  unitDir: string;
  servicePath: string;
  timerPath: string;
  serviceContent: string;
  timerContent: string;
  enableArgs: string[];
  disableArgs: string[];
  statusArgs: string[];
}

export interface WindowsSchtasksCommands {
  taskName: string;
  xmlPath: string;
  xmlContent: string;
  commandLine: string;
  createArgs: string[];
  deleteArgs: string[];
  queryArgs: string[];
}

export interface MacLaunchdPlist {
  label: string;
  plistPath: string;
  plistContent: string;
  loadArgs: string[];
  unloadArgs: string[];
  statusArgs: string[];
}

export interface OsSchedulerOptions {
  platform?: NodeJS.Platform;
  binaryPath?: string;
  dataDir?: string;
  homeDir?: string;
  resourcesPath?: string;
  execPath?: string;
  env?: NodeJS.ProcessEnv;
  argv?: readonly string[];
  dryRun?: boolean;
  execRunner?: SchedulerExecRunner;
  fsAdapter?: SchedulerFsAdapter;
  defaultIntervalMinutes?: number;
}

export interface ScheduledWakeupCapability {
  supported: boolean;
  hidden: boolean;
  message?: string;
}
