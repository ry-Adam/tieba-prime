import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { describe, it } from 'node:test';
import {
  CoreProcessManager,
  buildManagedChildEnv,
  buildSqliteDatabaseUrl,
  loadOrCreateMasterKey,
  redactSensitive,
} from '../src/main/core-process';

describe('R6F-03: core-process child env isolation and secret redaction', () => {
  it('strips ambient TIEBA_PRIME_* and arbitrary secrets from managed child env', () => {
    const parentEnv: NodeJS.ProcessEnv = {
      PATH: '/usr/local/bin:/usr/bin',
      HOME: '/home/tester',
      LANG: 'zh_CN.UTF-8',
      LC_ALL: 'zh_CN.UTF-8',
      XDG_CONFIG_HOME: '/home/tester/.config',
      HTTPS_PROXY: 'http://127.0.0.1:7890',
      TIEBA_PRIME_DESKTOP_BRIDGE_SECRET: 'ambient-forged-bridge-secret',
      TIEBA_PRIME_TRACE_LOGIN_PATH: '/tmp/trace.log',
      TIEBA_PRIME_DEV_SERVER_TOKEN: 'ambient-dev-token',
      OPENAI_API_KEY: 'sk-should-not-leak',
      AWS_SECRET_ACCESS_KEY: 'aws-should-not-leak',
    };

    const childEnv = buildManagedChildEnv(parentEnv, {
      TIEBA_PRIME_MODE: 'desktop_local',
      TIEBA_PRIME_DESKTOP_BRIDGE_SECRET: 'fresh-per-launch-secret',
    });

    assert.equal(childEnv.PATH, '/usr/local/bin:/usr/bin');
    assert.equal(childEnv.HOME, '/home/tester');
    assert.equal(childEnv.LANG, 'zh_CN.UTF-8');
    assert.equal(childEnv.LC_ALL, 'zh_CN.UTF-8');
    assert.equal(childEnv.XDG_CONFIG_HOME, '/home/tester/.config');
    assert.equal(childEnv.HTTPS_PROXY, 'http://127.0.0.1:7890');
    assert.equal(childEnv.TIEBA_PRIME_MODE, 'desktop_local');
    assert.equal(childEnv.TIEBA_PRIME_DESKTOP_BRIDGE_SECRET, 'fresh-per-launch-secret');
    assert.equal('TIEBA_PRIME_TRACE_LOGIN_PATH' in childEnv, false);
    assert.equal('TIEBA_PRIME_DEV_SERVER_TOKEN' in childEnv, false);
    assert.equal('OPENAI_API_KEY' in childEnv, false);
    assert.equal('AWS_SECRET_ACCESS_KEY' in childEnv, false);
  });

  it('redacts bridgeSecret, local tokens, BDUSS, and STOKEN in logs', () => {
    const bridgeSecret = 'a'.repeat(64);
    const localToken = 'b'.repeat(64);
    const raw = `err bridge=${bridgeSecret} token=${localToken} BDUSS=secretbduss123; STOKEN=secretstoken456`;
    const safe = redactSensitive(raw, [localToken, bridgeSecret]);
    assert.equal(safe.includes(bridgeSecret), false);
    assert.equal(safe.includes(localToken), false);
    assert.equal(safe.includes('secretbduss123'), false);
    assert.equal(safe.includes('secretstoken456'), false);
    assert.match(safe, /\[REDACTED_SECRET\]/);
    assert.match(safe, /BDUSS=\[REDACTED\]/);
    assert.match(safe, /STOKEN=\[REDACTED\]/);
  });

  it('returns null from fetchDesktopAccountCookies when core is not managed', async () => {
    const manager = new CoreProcessManager({ userDataDir: '/tmp/unused-tp-core' });
    const result = await manager.fetchDesktopAccountCookies('acc_1', 200);
    assert.equal(result, null);
  });

  it('tightens permissions to 0o600 when loading an existing master.key on POSIX', () => {
    if (process.platform === 'win32') return;
    const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'tp-key-perm-'));
    try {
      const keyPath = path.join(tmpDir, 'master.key');
      const existingKey = 'c'.repeat(64);
      fs.writeFileSync(keyPath, existingKey, { encoding: 'utf8', mode: 0o644 });
      fs.chmodSync(keyPath, 0o644);

      const loaded = loadOrCreateMasterKey(tmpDir);
      assert.equal(loaded, existingKey);

      const mode = fs.statSync(keyPath).mode & 0o777;
      assert.equal(mode, 0o600);
    } finally {
      fs.rmSync(tmpDir, { recursive: true, force: true });
    }
  });

  it('percent-encodes %, #, ? in Windows SQLite paths containing Chinese characters', () => {
    const winPath = 'C:\\Users\\张三\\贴吧#数据?v1%2\\prime.sqlite';
    const url = buildSqliteDatabaseUrl(winPath);
    assert.equal(url, 'sqlite:///C:/Users/张三/贴吧%23数据%3Fv1%252/prime.sqlite?mode=rwc');

    const posixPath = '/tmp/贴吧#测试?a%b/prime.sqlite';
    assert.equal(
      buildSqliteDatabaseUrl(posixPath),
      'sqlite:///tmp/贴吧%23测试%3Fa%25b/prime.sqlite?mode=rwc',
    );
  });
});
