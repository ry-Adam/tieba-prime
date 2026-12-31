import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import {
  DEFAULT_WAKEUP_INTERVAL_MINUTES,
  EPHEMERAL_UNSUPPORTED_MESSAGE,
  LAUNCHD_LABEL,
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
  configureScheduledWakeup,
  escapeSystemdArg,
  escapeXml,
  getScheduledWakeupCapability,
  getScheduledWakeupStatus,
  isEphemeralRuntimePath,
  isTestOrFixtureSchedulerMode,
  normalizeWakeupIntervalMinutes,
  quoteWindowsCommandArg,
  resolveDefaultBinaryPath,
  type SchedulerExecResult,
  type SchedulerFsAdapter,
} from '../src/main/os-scheduler';

function createMemoryFs(): {
  adapter: SchedulerFsAdapter;
  files: Map<string, string>;
  rawFiles: Map<string, Buffer>;
} {
  const files = new Map<string, string>();
  const rawFiles = new Map<string, Buffer>();
  const adapter: SchedulerFsAdapter = {
    existsSync: (p) => files.has(p) || rawFiles.has(p),
    readFileSync: (p) => {
      const value = files.get(p);
      if (value === undefined) throw new Error(`ENOENT: ${p}`);
      return value;
    },
    mkdirSync: () => {},
    writeFileSync: (p, content) => {
      if (Buffer.isBuffer(content)) {
        rawFiles.set(p, content);
        const body =
          content.length >= 2 && content[0] === 0xff && content[1] === 0xfe
            ? content.subarray(2).toString('utf16le')
            : content.toString('utf8');
        files.set(p, body);
      } else {
        files.set(p, content);
      }
    },
    unlinkSync: (p) => {
      files.delete(p);
      rawFiles.delete(p);
    },
  };
  return { adapter, files, rawFiles };
}

describe('os-scheduler path and interval helpers', () => {
  it('clamps and normalizes wakeup interval minutes safely', () => {
    assert.equal(normalizeWakeupIntervalMinutes(undefined), DEFAULT_WAKEUP_INTERVAL_MINUTES);
    assert.equal(normalizeWakeupIntervalMinutes(1), MIN_WAKEUP_INTERVAL_MINUTES);
    assert.equal(normalizeWakeupIntervalMinutes(99_999), MAX_WAKEUP_INTERVAL_MINUTES);
    assert.equal(normalizeWakeupIntervalMinutes(17.6), 18);
    assert.equal(normalizeWakeupIntervalMinutes(Number.NaN, 30), 30);
  });

  it('rejects control characters and empty paths', () => {
    assert.throws(() => assertSafeSchedulerPath('', '路径'));
    assert.throws(() => assertSafeSchedulerPath('   ', '路径'));
    assert.throws(() => assertSafeSchedulerPath('/tmp/bad\nExecStart=/bin/sh', '路径'));
    assert.throws(() => assertSafeSchedulerPath('/tmp/bad\0x', '路径'));
  });

  it('escapes systemd, Windows, and XML values cleanly', () => {
    assert.equal(
      escapeSystemdArg('/opt/My App/100% $HOME/"tieba"'),
      '"/opt/My App/100%% $$HOME/\\"tieba\\""',
    );
    assert.equal(
      quoteWindowsCommandArg('C:\\Program Files\\Tieba Prime\\tieba-prime.exe'),
      '"C:\\Program Files\\Tieba Prime\\tieba-prime.exe"',
    );
    assert.equal(quoteWindowsCommandArg('C:\\Tieba\\tieba-prime.exe'), 'C:\\Tieba\\tieba-prime.exe');
    assert.equal(escapeXml('a<b>c&"d"\'e\''), 'a&lt;b&gt;c&amp;&quot;d&quot;&apos;e&apos;');
  });

  it('detects Linux AppImage, Windows Portable, and macOS DMG/Translocation paths', () => {
    assert.equal(isEphemeralRuntimePath('/tmp/.mount_TiebaP123/resources/bin/tieba-prime', {}), true);
    assert.equal(
      isEphemeralRuntimePath('/opt/tieba-prime', { APPIMAGE: '/home/u/TiebaPrime.AppImage' }),
      true,
    );
    assert.equal(
      isEphemeralRuntimePath('C:\\Users\\A\\AppData\\Local\\Temp\\2\\nsA123.tmp\\tieba-prime.exe', {}),
      true,
    );
    assert.equal(
      isEphemeralRuntimePath('C:\\Program Files\\Tieba Prime\\tieba-prime.exe', {
        PORTABLE_EXECUTABLE_FILE: 'D:\\TiebaPrime-Portable.exe',
      }),
      true,
    );
    assert.equal(
      isEphemeralRuntimePath('/Volumes/Tieba Prime/贴吧 Prime.app/Contents/Resources/bin/tieba-prime', {}),
      true,
    );
    assert.equal(
      isEphemeralRuntimePath('/private/var/folders/x/AppTranslocation/abc/d/Tieba.app/Contents/MacOS/Tieba', {}),
      true,
    );
    assert.equal(isEphemeralRuntimePath('/opt/TiebaPrime/resources/bin/tieba-prime', {}), false);
    assert.equal(
      isEphemeralRuntimePath('C:\\Program Files\\Tieba Prime\\tieba-prime.exe', {}),
      false,
    );
    assert.equal(
      isEphemeralRuntimePath('/Applications/贴吧 Prime.app/Contents/Resources/bin/tieba-prime', {}),
      false,
    );
  });

  it('detects fixture and test-guard modes (R3-02)', () => {
    assert.equal(isTestOrFixtureSchedulerMode({}, ['node', 'app']), false);
    assert.equal(isTestOrFixtureSchedulerMode({}, ['node', 'app', '--fixture-mode']), true);
    assert.equal(isTestOrFixtureSchedulerMode({ TIEBA_PRIME_FIXTURE_MODE: '1' }, []), true);
    assert.equal(isTestOrFixtureSchedulerMode({ TIEBA_PRIME_TEST_GUARD: '1' }, []), true);
    assert.equal(isTestOrFixtureSchedulerMode({ TIEBA_PRIME_TEST_MODE: '1' }, []), true);
  });

  it('resolves macOS binary path from Contents/Resources instead of Contents/MacOS/resources', () => {
    assert.equal(
      resolveDefaultBinaryPath('darwin', {
        resourcesPath: '/Applications/贴吧 Prime.app/Contents/Resources',
        execPath: '/Applications/贴吧 Prime.app/Contents/MacOS/贴吧 Prime',
      }),
      '/Applications/贴吧 Prime.app/Contents/Resources/bin/tieba-prime',
    );
    assert.equal(
      resolveDefaultBinaryPath('darwin', {
        execPath: '/Applications/贴吧 Prime.app/Contents/MacOS/贴吧 Prime',
      }),
      '/Applications/贴吧 Prime.app/Contents/Resources/bin/tieba-prime',
    );
  });
});

describe('os-scheduler unit and command builders', () => {
  it('generates clean Linux systemd --user service and timer units with OnStartupSec', () => {
    const units = buildLinuxSystemdUnits({
      binaryPath: '/opt/Tieba Prime/tieba-prime',
      dataDir: '/home/demo/.config/Tieba Prime',
      intervalMinutes: 20,
      homeDir: '/home/demo',
    });

    assert.equal(units.serviceUnitName, SYSTEMD_SERVICE_UNIT);
    assert.equal(units.timerUnitName, SYSTEMD_TIMER_UNIT);
    assert.equal(
      units.servicePath,
      '/home/demo/.config/systemd/user/tieba-prime-due.service',
    );
    assert.equal(
      units.timerPath,
      '/home/demo/.config/systemd/user/tieba-prime-due.timer',
    );
    assert.match(units.serviceContent, /Type=oneshot/);
    assert.match(
      units.serviceContent,
      /ExecStart="\/opt\/Tieba Prime\/tieba-prime" --run-due-once --data-dir "\/home\/demo\/\.config\/Tieba Prime"/,
    );
    assert.match(units.timerContent, /OnActiveSec=1min/);
    assert.match(units.timerContent, /OnStartupSec=2min/);
    assert.doesNotMatch(units.timerContent, /OnBootSec=/);
    assert.match(units.timerContent, /OnUnitActiveSec=20min/);
    assert.doesNotMatch(units.timerContent, /Persistent=true/);
    assert.deepEqual(units.enableArgs, ['--user', 'enable', '--now', SYSTEMD_TIMER_UNIT]);
    assert.deepEqual(units.disableArgs, ['--user', 'disable', '--now', SYSTEMD_TIMER_UNIT]);
  });

  it('generates clean Windows Task Scheduler XML and schtasks /XML args', () => {
    const xml = buildWindowsTaskXml({
      binaryPath: 'C:\\Program Files\\Tieba & Prime\\tieba-prime.exe',
      dataDir: 'C:\\Users\\Alice\\AppData\\Roaming\\Tieba <Prime>',
      intervalMinutes: 15,
    });
    assert.match(xml, /<\?xml version="1\.0" encoding="UTF-16"\?>/);
    assert.match(xml, /<DisallowStartIfOnBatteries>false<\/DisallowStartIfOnBatteries>/);
    assert.match(xml, /<StopIfGoingOnBatteries>false<\/StopIfGoingOnBatteries>/);
    assert.match(xml, /<Hidden>true<\/Hidden>/);
    assert.match(xml, /<Interval>PT15M<\/Interval>/);
    assert.match(xml, /<Command>C:\\Program Files\\Tieba &amp; Prime\\tieba-prime\.exe<\/Command>/);
    assert.match(xml, /Tieba &lt;Prime&gt;/);

    const cmds = buildWindowsSchtasksCommands({
      binaryPath: 'C:\\Program Files\\Tieba Prime\\tieba-prime.exe',
      dataDir: 'C:\\Users\\Alice\\AppData\\Roaming\\Tieba Prime',
      intervalMinutes: 15,
    });

    assert.equal(cmds.taskName, WINDOWS_TASK_NAME);
    assert.equal(
      cmds.commandLine,
      '"C:\\Program Files\\Tieba Prime\\tieba-prime.exe" --run-due-once --data-dir "C:\\Users\\Alice\\AppData\\Roaming\\Tieba Prime"',
    );
    assert.deepEqual(cmds.createArgs, [
      '/Create',
      '/TN',
      WINDOWS_TASK_NAME,
      '/XML',
      cmds.xmlPath,
      '/F',
    ]);
    assert.deepEqual(cmds.deleteArgs, ['/Delete', '/F', '/TN', WINDOWS_TASK_NAME]);
    assert.deepEqual(cmds.queryArgs, ['/Query', '/TN', WINDOWS_TASK_NAME, '/XML']);
  });

  it('generates properly XML-escaped macOS launchd plist', () => {
    const plist = buildMacLaunchdPlist({
      binaryPath: '/Applications/Tieba & Prime.app/Contents/Resources/bin/tieba-prime',
      dataDir: '/Users/demo/Library/Application Support/Tieba <Prime>',
      intervalMinutes: 30,
      homeDir: '/Users/demo',
    });

    assert.equal(plist.label, LAUNCHD_LABEL);
    assert.equal(
      plist.plistPath,
      '/Users/demo/Library/LaunchAgents/com.tiebaprime.duerunner.plist',
    );
    assert.match(plist.plistContent, /Tieba &amp; Prime\.app/);
    assert.match(plist.plistContent, /Tieba &lt;Prime&gt;/);
    assert.match(plist.plistContent, /<string>--run-due-once<\/string>/);
    assert.match(plist.plistContent, /<integer>1800<\/integer>/);
  });
});

describe('os-scheduler runtime API (safety guards, error honesty & mocked seams)', () => {
  it('supports dry-run mode without invoking commands or touching filesystem', async () => {
    let execCalled = false;
    const execRunner = async (): Promise<SchedulerExecResult> => {
      execCalled = true;
      return { exitCode: 0, stdout: '', stderr: '' };
    };
    const { adapter, files } = createMemoryFs();

    const status = await getScheduledWakeupStatus({
      platform: 'linux',
      dryRun: true,
      binaryPath: '/opt/tieba-prime',
      dataDir: '/home/demo/.tieba-prime',
      homeDir: '/home/demo',
      env: {},
      argv: [],
      execRunner,
      fsAdapter: adapter,
    });
    assert.equal(status.dryRun, true);
    assert.equal(status.supported, true);
    assert.equal(status.mechanism, 'systemd-user');

    const res = await configureScheduledWakeup(true, 30, {
      platform: 'linux',
      dryRun: true,
      binaryPath: '/opt/tieba-prime',
      dataDir: '/home/demo/.tieba-prime',
      homeDir: '/home/demo',
      env: {},
      argv: [],
      execRunner,
      fsAdapter: adapter,
    });
    assert.equal(res.dryRun, true);
    assert.equal(res.enabled, true);
    assert.equal(res.intervalMinutes, 30);
    assert.equal(execCalled, false);
    assert.equal(files.size, 0);
  });

  it('rejects ephemeral paths and test/fixture modes without writing any timer (R3-02)', async () => {
    let execCalled = false;
    const execRunner = async (): Promise<SchedulerExecResult> => {
      execCalled = true;
      return { exitCode: 0, stdout: '', stderr: '' };
    };
    const { adapter, files } = createMemoryFs();
    files.set('/tmp/.mount_TiebaP999/resources/bin/tieba-prime', 'bin');
    files.set('/opt/tieba-prime', 'bin');

    const appImageRes = await configureScheduledWakeup(true, 15, {
      platform: 'linux',
      binaryPath: '/tmp/.mount_TiebaP999/resources/bin/tieba-prime',
      dataDir: '/home/tester/.tieba-prime',
      homeDir: '/home/tester',
      env: {},
      argv: [],
      execRunner,
      fsAdapter: adapter,
    });
    assert.equal(appImageRes.ok, false);
    assert.equal(appImageRes.supported, false);
    assert.equal(appImageRes.enabled, false);
    assert.equal(appImageRes.message, EPHEMERAL_UNSUPPORTED_MESSAGE);

    const testGuardRes = await configureScheduledWakeup(true, 15, {
      platform: 'linux',
      binaryPath: '/opt/tieba-prime',
      dataDir: '/home/tester/.tieba-prime',
      homeDir: '/home/tester',
      env: { TIEBA_PRIME_TEST_MODE: '1' },
      argv: [],
      execRunner,
      fsAdapter: adapter,
    });
    assert.equal(testGuardRes.ok, false);
    assert.equal(testGuardRes.supported, false);
    assert.equal(testGuardRes.message, EPHEMERAL_UNSUPPORTED_MESSAGE);

    const fixtureCap = getScheduledWakeupCapability({
      platform: 'linux',
      binaryPath: '/opt/tieba-prime',
      env: {},
      argv: ['electron', '.', '--fixture-mode'],
    });
    assert.equal(fixtureCap.supported, false);
    assert.equal(fixtureCap.hidden, true);

    assert.equal(execCalled, false);
  });

  it('writes Linux systemd units, verifies binary existence in status, and refuses false-ok on disable failure (R3-03)', async () => {
    const calls: Array<{ cmd: string; args: readonly string[] }> = [];
    const { adapter, files } = createMemoryFs();
    const binPath = '/opt/tieba-prime';
    files.set(binPath, 'binary');
    let failDisable = false;
    let timerEnabled = false;

    const execRunner = async (
      cmd: string,
      args: readonly string[],
    ): Promise<SchedulerExecResult> => {
      calls.push({ cmd, args });
      if (args.includes('enable')) {
        timerEnabled = true;
        return { exitCode: 0, stdout: '', stderr: '' };
      }
      if (args.includes('disable')) {
        if (failDisable) {
          return { exitCode: 1, stdout: '', stderr: 'Permission denied' };
        }
        timerEnabled = false;
        return { exitCode: 0, stdout: '', stderr: '' };
      }
      if (args.includes('is-enabled')) {
        return {
          exitCode: timerEnabled ? 0 : 1,
          stdout: timerEnabled ? 'enabled\n' : 'disabled\n',
          stderr: '',
        };
      }
      return { exitCode: 0, stdout: '', stderr: '' };
    };

    const on = await configureScheduledWakeup(true, 25, {
      platform: 'linux',
      homeDir: '/home/tester',
      binaryPath: binPath,
      dataDir: '/home/tester/.tieba-prime',
      env: {},
      argv: [],
      execRunner,
      fsAdapter: adapter,
    });
    assert.equal(on.ok, true);
    assert.equal(on.active, true);
    assert.equal(on.enabled, true);
    assert.equal(on.intervalMinutes, 25);

    const st = await getScheduledWakeupStatus({
      platform: 'linux',
      homeDir: '/home/tester',
      binaryPath: binPath,
      dataDir: '/home/tester/.tieba-prime',
      env: {},
      argv: [],
      execRunner,
      fsAdapter: adapter,
    });
    assert.equal(st.ok, true);
    assert.equal(st.active, true);
    assert.equal(st.enabled, true);
    assert.equal(st.intervalMinutes, 25);

    // Deleting the target binary must cause status self-check to report inactive.
    files.delete(binPath);
    const staleStatus = await getScheduledWakeupStatus({
      platform: 'linux',
      homeDir: '/home/tester',
      binaryPath: binPath,
      dataDir: '/home/tester/.tieba-prime',
      env: {},
      argv: [],
      execRunner,
      fsAdapter: adapter,
    });
    assert.equal(staleStatus.active, false);
    assert.equal(staleStatus.enabled, false);
    assert.equal(staleStatus.ok, false);
    files.set(binPath, 'binary');

    // R3-03: disable failure must report ok: false, enabled: true and keep unit files.
    failDisable = true;
    const failedOff = await configureScheduledWakeup(false, 25, {
      platform: 'linux',
      homeDir: '/home/tester',
      binaryPath: binPath,
      dataDir: '/home/tester/.tieba-prime',
      env: {},
      argv: [],
      execRunner,
      fsAdapter: adapter,
    });
    assert.equal(failedOff.ok, false);
    assert.equal(failedOff.enabled, true);
    assert.equal(files.has('/home/tester/.config/systemd/user/tieba-prime-due.timer'), true);

    failDisable = false;
    const off = await configureScheduledWakeup(false, 25, {
      platform: 'linux',
      homeDir: '/home/tester',
      binaryPath: binPath,
      dataDir: '/home/tester/.tieba-prime',
      env: {},
      argv: [],
      execRunner,
      fsAdapter: adapter,
    });
    assert.equal(off.ok, true);
    assert.equal(off.enabled, false);
    assert.equal(files.has('/home/tester/.config/systemd/user/tieba-prime-due.timer'), false);
    assert.equal(calls.some((c) => c.cmd === 'systemctl' && c.args.includes('enable')), true);
    assert.equal(calls.some((c) => c.cmd === 'systemctl' && c.args.includes('disable')), true);
  });

  it('handles Windows XML schtasks enable/disable, R3-03 failure honesty, and macOS disable failure', async () => {
    const calls: Array<{ cmd: string; args: readonly string[] }> = [];
    const { adapter, files, rawFiles } = createMemoryFs();
    const winBin = 'C:\\Tieba\\tieba-prime.exe';
    files.set(winBin, 'binary');
    let failWinDelete = false;
    let capturedXml = '';
    let capturedRawXml: Buffer | undefined;

    const execRunner = async (
      cmd: string,
      args: readonly string[],
    ): Promise<SchedulerExecResult> => {
      calls.push({ cmd, args });
      if (args[0] === '/Create') {
        const xmlIdx = args.indexOf('/XML');
        if (xmlIdx !== -1 && args[xmlIdx + 1]) {
          capturedXml = files.get(args[xmlIdx + 1]) ?? '';
          capturedRawXml = rawFiles.get(args[xmlIdx + 1]);
        }
        return { exitCode: 0, stdout: '', stderr: '' };
      }
      if (args[0] === '/Delete' && failWinDelete) {
        return { exitCode: 1, stdout: '', stderr: 'Access denied' };
      }
      if (args[0] === '/Query') {
        return { exitCode: 0, stdout: capturedXml, stderr: '' };
      }
      return { exitCode: 0, stdout: '', stderr: '' };
    };

    const winOn = await configureScheduledWakeup(true, 15, {
      platform: 'win32',
      binaryPath: winBin,
      dataDir: 'C:\\Tieba\\data',
      env: {},
      argv: [],
      execRunner,
      fsAdapter: adapter,
    });
    assert.equal(winOn.ok, true);
    assert.equal(winOn.active, true);
    assert.equal(winOn.enabled, true);
    assert.equal(winOn.mechanism, 'schtasks');
    assert.equal(calls[0].cmd, 'schtasks.exe');
    assert.equal(calls[0].args[0], '/Create');
    assert.equal(calls[0].args.includes('/XML'), true);
    assert.ok(capturedRawXml);
    assert.equal(capturedRawXml[0], 0xff);
    assert.equal(capturedRawXml[1], 0xfe);
    assert.match(capturedXml, /encoding="UTF-16"/);
    assert.match(capturedXml, /<DisallowStartIfOnBatteries>false<\/DisallowStartIfOnBatteries>/);

    failWinDelete = true;
    const winFailOff = await configureScheduledWakeup(false, 15, {
      platform: 'win32',
      binaryPath: winBin,
      dataDir: 'C:\\Tieba\\data',
      env: {},
      argv: [],
      execRunner,
      fsAdapter: adapter,
    });
    assert.equal(winFailOff.ok, false);
    assert.equal(winFailOff.enabled, true);

    failWinDelete = false;
    const winOff = await configureScheduledWakeup(false, 15, {
      platform: 'win32',
      binaryPath: winBin,
      dataDir: 'C:\\Tieba\\data',
      env: {},
      argv: [],
      execRunner,
      fsAdapter: adapter,
    });
    assert.equal(winOff.ok, true);
    assert.equal(winOff.enabled, false);

    // macOS R3-03 unload failure
    const macFs = createMemoryFs();
    const macBin = '/Applications/Tieba.app/Contents/Resources/bin/tieba-prime';
    const macPlist = '/Users/demo/Library/LaunchAgents/com.tiebaprime.duerunner.plist';
    macFs.files.set(macBin, 'bin');
    macFs.files.set(macPlist, '<plist/>');
    const macFailOff = await configureScheduledWakeup(false, 15, {
      platform: 'darwin',
      homeDir: '/Users/demo',
      binaryPath: macBin,
      dataDir: '/Users/demo/Library/Application Support/Tieba Prime',
      env: {},
      argv: [],
      fsAdapter: macFs.adapter,
      execRunner: async () => ({ exitCode: 1, stdout: '', stderr: 'Operation not permitted' }),
    });
    assert.equal(macFailOff.ok, false);
    assert.equal(macFailOff.enabled, true);
    assert.equal(macFs.files.has(macPlist), true);

    const unsupported = await getScheduledWakeupStatus({ platform: 'freebsd', env: {}, argv: [] });
    assert.equal(unsupported.supported, false);
    assert.equal(unsupported.mechanism, 'unsupported');
    assert.equal(unsupported.enabled, false);
  });

  it('rolls back macOS launchd plist when launchctl load fails or throws', async () => {
    const files = new Map<string, string>();
    const fsAdapter = {
      existsSync: (p: string) => files.has(p),
      readFileSync: (p: string) => files.get(p) ?? '',
      mkdirSync: () => {},
      writeFileSync: (p: string, content: string | Buffer) => {
        files.set(p, Buffer.isBuffer(content) ? content.toString('utf8') : content);
      },
      unlinkSync: (p: string) => {
        files.delete(p);
      },
    };
    const binPath = '/Applications/Tieba Prime.app/Contents/Resources/bin/tieba-prime';
    files.set(binPath, 'binary');
    const plistPath = '/Users/demo/Library/LaunchAgents/io.github.ry-adam.tiebaprime.due-runner.plist';

    const failExit = await configureScheduledWakeup(true, 15, {
      platform: 'darwin',
      binaryPath: binPath,
      dataDir: '/Users/demo/Library/Application Support/Tieba Prime',
      homeDir: '/Users/demo',
      env: {},
      argv: [],
      fsAdapter,
      execRunner: async (_cmd, args) => {
        if (args[0] === 'load') return { exitCode: 5, stdout: '', stderr: 'load failed' };
        return { exitCode: 0, stdout: '', stderr: '' };
      },
    });
    assert.equal(failExit.ok, false);
    assert.equal(files.has(plistPath), false, 'plist must be rolled back on non-zero load');

    const failThrow = await configureScheduledWakeup(true, 15, {
      platform: 'darwin',
      binaryPath: binPath,
      dataDir: '/Users/demo/Library/Application Support/Tieba Prime',
      homeDir: '/Users/demo',
      env: {},
      argv: [],
      fsAdapter,
      execRunner: async (_cmd, args) => {
        if (args[0] === 'load') throw new Error('spawn failed');
        return { exitCode: 0, stdout: '', stderr: '' };
      },
    });
    assert.equal(failThrow.ok, false);
    assert.equal(files.has(plistPath), false, 'plist must be rolled back when launchctl throws');
  });
});
