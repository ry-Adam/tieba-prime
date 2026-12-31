import assert from 'node:assert/strict';
import Module from 'node:module';
import test from 'node:test';
import type * as BrowserTabsModule from './browser-tabs';

function loadBrowserTabsHelpers(): typeof BrowserTabsModule {
  const internalModule = Module as unknown as {
    _load: (request: string, parent: NodeModule | null, isMain: boolean) => unknown;
  };
  const originalLoad = internalModule._load;
  internalModule._load = function patchedLoad(request, parent, isMain) {
    if (request === 'electron') {
      return {
        Menu: { buildFromTemplate: () => ({ popup: () => {} }) },
        WebContentsView: class {},
        clipboard: { writeText: () => {} },
        session: { fromPartition: () => ({}) },
        shell: { openExternal: async () => {} },
      };
    }
    return originalLoad.call(this, request, parent, isMain);
  };
  try {
    // eslint-disable-next-line @typescript-eslint/no-require-imports
    return require('./browser-tabs') as typeof BrowserTabsModule;
  } finally {
    internalModule._load = originalLoad;
  }
}

const {
  buildLoginTraceLine,
  isTiebaHostUrl,
  resolveBaiduAuthCookies,
  sanitizeDesktopUserAgent,
} = loadBrowserTabsHelpers();

test('sanitizeDesktopUserAgent strips Electron and app name tokens', () => {
  const raw =
    'Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) @tieba-prime/desktop/0.1.0 Chrome/134.0.6998.205 Electron/35.7.5 Safari/537.36';
  assert.equal(
    sanitizeDesktopUserAgent(raw),
    'Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.6998.205 Safari/537.36',
  );

  const alt =
    'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 tieba-prime-desktop/0.1.0 Chrome/134.0.0.0 Electron/35.7.5 Safari/537.36';
  assert.equal(
    sanitizeDesktopUserAgent(alt),
    'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/134.0.0.0 Safari/537.36',
  );
});

test('resolveBaiduAuthCookies prefers tieba-scoped STOKEN and falls back to BDUSS_BFESS', () => {
  const fallback = resolveBaiduAuthCookies(
    [],
    [
      { name: 'BDUSS_BFESS', value: 'bfess-value-1234567890' },
      { name: 'STOKEN', value: 'passport-stoken' },
    ],
  );
  assert.deepEqual(fallback, {
    bduss: 'bfess-value-1234567890',
    stoken: 'passport-stoken',
    hasTiebaStoken: false,
  });

  const preferred = resolveBaiduAuthCookies(
    [
      { name: 'BDUSS', value: 'tieba-bduss-1234567890' },
      { name: 'STOKEN', value: 'tieba-stoken' },
    ],
    [
      { name: 'BDUSS', value: 'domain-bduss-1234567890' },
      { name: 'STOKEN', value: 'passport-stoken' },
    ],
  );
  assert.deepEqual(preferred, {
    bduss: 'tieba-bduss-1234567890',
    stoken: 'tieba-stoken',
    hasTiebaStoken: true,
  });
});

test('isTiebaHostUrl strictly matches tieba.baidu.com hosts', () => {
  assert.equal(isTiebaHostUrl('https://tieba.baidu.com/index.html'), true);
  assert.equal(isTiebaHostUrl('https://passport.baidu.com/v2/?login'), false);
  assert.equal(isTiebaHostUrl('https://evil-tieba.baidu.com.example.org/'), false);
});

test('buildLoginTraceLine emits only sanitized fields with zero raw secrets', () => {
  const line = buildLoginTraceLine({
    step: 'stoken_exchange',
    host: 'passport.baidu.com',
    path: '/index.html',
    httpStatus: 200,
    status: 'redirect',
    hasBduss: true,
    hasStoken: false,
    latencyMs: 12,
  });
  const parsed = JSON.parse(line) as Record<string, unknown>;
  assert.equal(parsed.step, 'stoken_exchange');
  assert.equal(parsed.host, 'passport.baidu.com');
  assert.equal(parsed.hasBduss, true);
  assert.equal(parsed.hasStoken, false);
  assert.equal('bduss' in parsed, false);
  assert.equal('stoken' in parsed, false);
});
