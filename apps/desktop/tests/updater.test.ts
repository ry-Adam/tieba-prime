import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';
import {
  computeFileSha256,
  downloadAndInstallUpdate,
  parseSha256Sums,
  sanitizeUpdateFileName,
  validateUpdateDownloadUrl,
  validateUpdateReleaseUrl,
} from '../src/main/updater';

test('validateUpdateDownloadUrl allows official github, release assets, and configured mirror only', () => {
  assert.doesNotThrow(() =>
    validateUpdateDownloadUrl(
      'https://github.com/ry-Adam/tieba-prime/releases/download/v0.2.0/TiebaPrime-Setup.exe',
    ),
  );
  assert.doesNotThrow(() =>
    validateUpdateDownloadUrl(
      'https://objects.githubusercontent.com/github-production-release-asset-2e65be/1234/file',
    ),
  );
  assert.doesNotThrow(() =>
    validateUpdateDownloadUrl(
      'https://release-assets.githubusercontent.com/asset/1234',
    ),
  );
  assert.doesNotThrow(() =>
    validateUpdateDownloadUrl(
      'https://ghproxy.example.com/https://github.com/ry-Adam/tieba-prime/releases/download/v0.2.0/app.AppImage',
      'https://ghproxy.example.com/',
    ),
  );

  // Reject wrong repo, wrong domain, http, credentials, private IPs, and mismatched mirror.
  assert.throws(() =>
    validateUpdateDownloadUrl(
      'https://github.com/other-user/other-repo/releases/download/v0.2.0/evil.exe',
    ),
  );
  assert.throws(() =>
    validateUpdateDownloadUrl('http://github.com/ry-Adam/tieba-prime/releases/latest'),
  );
  assert.throws(() =>
    validateUpdateDownloadUrl('https://evil.example.com/TiebaPrime-Setup.exe'),
  );
  assert.throws(() =>
    validateUpdateDownloadUrl(
      'https://user:pass@github.com/ry-Adam/tieba-prime/releases/download/v0.2.0/a.exe',
    ),
  );
  assert.throws(() =>
    validateUpdateDownloadUrl('https://127.0.0.1/app.exe', 'https://127.0.0.1'),
  );
  assert.throws(() =>
    validateUpdateDownloadUrl(
      'https://other-mirror.example.com/app.exe',
      'https://ghproxy.example.com/',
    ),
  );
});

test('validateUpdateReleaseUrl allows only ry-Adam/tieba-prime GitHub URLs', () => {
  assert.doesNotThrow(() =>
    validateUpdateReleaseUrl('https://github.com/ry-Adam/tieba-prime/releases'),
  );
  assert.doesNotThrow(() =>
    validateUpdateReleaseUrl('https://github.com/ry-Adam/tieba-prime/releases/tag/v0.2.0'),
  );
  assert.throws(() => validateUpdateReleaseUrl('https://github.com/other/tieba-prime/releases'));
  assert.throws(() => validateUpdateReleaseUrl('http://github.com/ry-Adam/tieba-prime/releases'));
});

test('sanitizeUpdateFileName blocks path traversal and unsafe characters', () => {
  assert.equal(sanitizeUpdateFileName('../../etc/passwd'), 'passwd');
  assert.equal(sanitizeUpdateFileName('..\\..\\TiebaPrime-Setup.exe'), 'TiebaPrime-Setup.exe');
  assert.equal(sanitizeUpdateFileName('TiebaPrime 0.2.0 (x64).AppImage'), 'TiebaPrime_0.2.0__x64_.AppImage');
  assert.throws(() => sanitizeUpdateFileName('..'));
  assert.throws(() => sanitizeUpdateFileName('   '));
});

test('parseSha256Sums handles double-space, binary asterisk, and directory prefixes', () => {
  const hashA = 'a'.repeat(64);
  const hashB = 'b'.repeat(64);
  const text = [
    '# comment line',
    `${hashA}  TiebaPrime-Setup.exe`,
    `${hashB} *dist/TiebaPrime-0.2.0-x86_64.AppImage`,
  ].join('\n');

  assert.equal(parseSha256Sums(text, 'TiebaPrime-Setup.exe'), hashA);
  assert.equal(parseSha256Sums(text, 'TiebaPrime-0.2.0-x86_64.AppImage'), hashB);
  assert.equal(parseSha256Sums(text, 'Missing.dmg'), null);
});

test('downloadAndInstallUpdate verifies sha256 and deletes corrupted download', async () => {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'tieba-prime-updater-'));
  try {
    const payload = Buffer.from('demo-update-binary-payload');
    const validHash = crypto.createHash('sha256').update(payload).digest('hex');

    // 1. Valid checksum -> keeps file and shows in folder on linux.
    let shownPath = '';
    const okRes = await downloadAndInstallUpdate(
      {
        downloadUrl: 'https://github.com/ry-Adam/tieba-prime/releases/download/v0.2.0/TiebaPrime-0.2.0-x86_64.AppImage',
        fileName: 'TiebaPrime-0.2.0-x86_64.AppImage',
        checksumsUrl: 'https://github.com/ry-Adam/tieba-prime/releases/download/v0.2.0/SHA256SUMS.txt',
        expectedAssetName: 'TiebaPrime-0.2.0-x86_64.AppImage',
      },
      {
        downloadsDir: tmpDir,
        platform: 'linux',
        openPath: async () => '',
        showItemInFolder: (p) => {
          shownPath = p;
        },
        fetchImpl: async (input) => {
          const url = String(input);
          if (url.endsWith('SHA256SUMS.txt')) {
            return new Response(`${validHash}  TiebaPrime-0.2.0-x86_64.AppImage\n`, {
              status: 200,
            });
          }
          return new Response(payload, {
            status: 200,
            headers: { 'content-length': String(payload.byteLength) },
          });
        },
      },
    );

    assert.equal(okRes.ok, true);
    assert.equal(okRes.verified, true);
    assert.equal(shownPath, okRes.filePath);
    assert.equal(await computeFileSha256(okRes.filePath!), validHash);

    // 2. Mismatched checksum -> deletes file immediately and returns ok: false.
    const badFileName = 'TiebaPrime-bad.AppImage';
    const badHash = '0'.repeat(64);
    const badRes = await downloadAndInstallUpdate(
      {
        downloadUrl: `https://github.com/ry-Adam/tieba-prime/releases/download/v0.2.0/${badFileName}`,
        fileName: badFileName,
        checksumsUrl: 'https://github.com/ry-Adam/tieba-prime/releases/download/v0.2.0/SHA256SUMS.txt',
        expectedAssetName: badFileName,
      },
      {
        downloadsDir: tmpDir,
        platform: 'linux',
        openPath: async () => '',
        showItemInFolder: () => {},
        fetchImpl: async (input) => {
          const url = String(input);
          if (url.endsWith('SHA256SUMS.txt')) {
            return new Response(`${badHash}  ${badFileName}\n`, { status: 200 });
          }
          return new Response(payload, {
            status: 200,
            headers: { 'content-length': String(payload.byteLength) },
          });
        },
      },
    );

    assert.equal(badRes.ok, false);
    assert.equal(fs.existsSync(path.join(tmpDir, badFileName)), false);
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

test('downloadAndInstallUpdate enforces checksum presence, validated manual redirects, and maxBytes', async () => {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'tieba-updater-sec-'));
  try {
    const payload = Buffer.from('verified-installer-payload');
    const validHash = crypto.createHash('sha256').update(payload).digest('hex');
    const fileName = 'TiebaPrime-sec.AppImage';
    const baseUrl = `https://github.com/ry-Adam/tieba-prime/releases/download/v0.2.0/${fileName}`;
    const checksumsUrl =
      'https://github.com/ry-Adam/tieba-prime/releases/download/v0.2.0/SHA256SUMS.txt';

    // 1. Missing checksumsUrl -> rejected before launching.
    let launched = false;
    const missingCsRes = await downloadAndInstallUpdate(
      { downloadUrl: baseUrl, fileName },
      {
        downloadsDir: tmpDir,
        platform: 'linux',
        openPath: async () => {
          launched = true;
          return '';
        },
        showItemInFolder: () => {
          launched = true;
        },
        fetchImpl: async () => new Response(payload, { status: 200 }),
      },
    );
    assert.equal(missingCsRes.ok, false);
    assert.equal(launched, false);

    // 2. Redirect to disallowed external/internal host -> rejected.
    const evilRedirectRes = await downloadAndInstallUpdate(
      { downloadUrl: baseUrl, fileName, checksumsUrl, expectedAssetName: fileName },
      {
        downloadsDir: tmpDir,
        platform: 'linux',
        openPath: async () => '',
        showItemInFolder: () => {},
        fetchImpl: async () =>
          new Response(null, {
            status: 302,
            headers: { location: 'http://127.0.0.1:9999/evil.AppImage' },
          }),
      },
    );
    assert.equal(evilRedirectRes.ok, false);
    assert.equal(fs.existsSync(path.join(tmpDir, fileName)), false);

    // 3. Redirect chain exceeding 5 hops -> rejected.
    let hopCount = 0;
    const tooManyHopsRes = await downloadAndInstallUpdate(
      { downloadUrl: baseUrl, fileName, checksumsUrl, expectedAssetName: fileName },
      {
        downloadsDir: tmpDir,
        platform: 'linux',
        openPath: async () => '',
        showItemInFolder: () => {},
        fetchImpl: async () => {
          hopCount += 1;
          return new Response(null, {
            status: 302,
            headers: {
              location: `https://objects.githubusercontent.com/hop-${hopCount}/${fileName}`,
            },
          });
        },
      },
    );
    assert.equal(tooManyHopsRes.ok, false);
    assert.match(tooManyHopsRes.error ?? '', /重定向次数/);

    // 4. Valid redirect to objects.githubusercontent.com -> succeeds.
    const validRedirectRes = await downloadAndInstallUpdate(
      { downloadUrl: baseUrl, fileName, checksumsUrl, expectedAssetName: fileName },
      {
        downloadsDir: tmpDir,
        platform: 'linux',
        openPath: async () => '',
        showItemInFolder: () => {},
        fetchImpl: async (input) => {
          const url = String(input);
          if (url === baseUrl) {
            return new Response(null, {
              status: 302,
              headers: {
                location: `https://objects.githubusercontent.com/github-production-release-asset/${fileName}`,
              },
            });
          }
          if (url === checksumsUrl) {
            return new Response(`${validHash}  ${fileName}\n`, { status: 200 });
          }
          return new Response(payload, {
            status: 200,
            headers: { 'content-length': String(payload.byteLength) },
          });
        },
      },
    );
    assert.equal(validRedirectRes.ok, true);
    assert.equal(validRedirectRes.verified, true);

    // 5. Payload exceeding maxBytes -> rejected and cleaned up.
    const oversizedName = 'TiebaPrime-big.AppImage';
    const oversizedRes = await downloadAndInstallUpdate(
      {
        downloadUrl: `https://github.com/ry-Adam/tieba-prime/releases/download/v0.2.0/${oversizedName}`,
        fileName: oversizedName,
        checksumsUrl,
        expectedAssetName: oversizedName,
      },
      {
        downloadsDir: tmpDir,
        platform: 'linux',
        maxBytes: 10,
        openPath: async () => '',
        showItemInFolder: () => {},
        fetchImpl: async () => new Response(Buffer.alloc(32, 0x41), { status: 200 }),
      },
    );
    assert.equal(oversizedRes.ok, false);
    assert.match(oversizedRes.error ?? '', /体积超出/);
    assert.equal(fs.existsSync(path.join(tmpDir, oversizedName)), false);
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});
