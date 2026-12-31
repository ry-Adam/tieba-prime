// 在 apps/web 下执行：node --test src/tests/tieba-link.test.mjs
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

import {
  decodePercentSmart,
  describeParsedTiebaTarget,
  isTiebaLink,
  needsRemoteResolve,
  parseTiebaLink,
} from '../lib/utils/tieba-link.ts';

const webSrc = fileURLToPath(new URL('..', import.meta.url));
const readSrc = (rel) => readFileSync(join(webSrc, rel), 'utf8');

test('decodePercentSmart decodes UTF-8 CJK sequences cleanly', () => {
  assert.equal(decodePercentSmart('%E6%91%84%E5%BD%B1'), '摄影');
  assert.equal(decodePercentSmart('a+%E6%91%84%E5%BD%B1'), 'a+摄影');
});

test('decodePercentSmart falls back to GB18030 for legacy GBK Tieba links', () => {
  assert.equal(decodePercentSmart('%C9%E3%D3%B0'), '摄影');
  assert.equal(decodePercentSmart('prefix_%C9%E3%D3%B0_suffix'), 'prefix_摄影_suffix');
});

test('decodePercentSmart preserves malformed or truncated percent sequences', () => {
  assert.equal(decodePercentSmart('100%ZZ%2'), '100%ZZ%2');
  assert.equal(decodePercentSmart(''), '');
});

test('parses standard /p/<tid> thread URL with pid, cid, see_lz, and fid', () => {
  const parsed = parseTiebaLink(
    'https://tieba.baidu.com/p/123456789?pid=987654321&cid=111222333&see_lz=1&fid=42',
  );
  assert.deepEqual(parsed, {
    kind: 'thread',
    tid: 123456789,
    fid: 42,
    pid: 987654321,
    cid: 111222333,
    seeLz: true,
    rawUrl: 'https://tieba.baidu.com/p/123456789?pid=987654321&cid=111222333&see_lz=1&fid=42',
  });
});

test('parses /p/<tid>#<pid> and #<pid>_<cid> fragments', () => {
  assert.equal(parseTiebaLink('https://tieba.baidu.com/p/555666#777888')?.pid, 777888);
  const pair = parseTiebaLink('https://tieba.baidu.com/p/555666#777888_999000');
  assert.equal(pair?.kind, 'thread');
  assert.equal(pair?.pid, 777888);
  assert.equal(pair?.cid, 999000);
});

test('parses see_lz=0 as explicit false', () => {
  const parsed = parseTiebaLink('https://tieba.baidu.com/p/12345?see_lz=0');
  assert.equal(parsed?.kind, 'thread');
  assert.equal(parsed?.seeLz, false);
});

test('parses all supported Tieba web domains', () => {
  for (const host of [
    'tieba.baidu.com',
    'c.tieba.baidu.com',
    'wapp.baidu.com',
    'tiebac.baidu.com',
    'm.tieba.com',
    'tieba.baidu.com.cn',
  ]) {
    const parsed = parseTiebaLink(`https://${host}/p/888999`);
    assert.equal(parsed?.kind, 'thread', `host ${host} should parse thread`);
    assert.equal(parsed?.tid, 888999);
    assert.equal(isTiebaLink(`https://${host}/p/888999`), true);
  }
});

test('parses legacy GBK /f?kw=%C9%E3%D3%B0&tab=good', () => {
  const parsed = parseTiebaLink('http://tieba.baidu.com/f?kw=%C9%E3%D3%B0&tab=good');
  assert.deepEqual(parsed, {
    kind: 'forum',
    kw: '摄影',
    tab: 'good',
    rawUrl: 'http://tieba.baidu.com/f?kw=%C9%E3%D3%B0&tab=good',
  });
});

test('parses UTF-8 /f?kw=... and strips trailing 吧', () => {
  const parsed = parseTiebaLink('https://tieba.baidu.com/f?kw=%E6%91%84%E5%BD%B1%E5%90%A7&ie=utf-8');
  assert.equal(parsed?.kind, 'forum');
  assert.equal(parsed?.kw, '摄影');
  assert.equal(parsed?.tab, undefined);
});

test('parses /f/good?kw=... and /f?fid=...', () => {
  const good = parseTiebaLink('https://tieba.baidu.com/f/good?kw=%E6%91%84%E5%BD%B1');
  assert.equal(good?.kind, 'forum');
  assert.equal(good?.tab, 'good');

  const byFid = parseTiebaLink('https://tieba.baidu.com/f?fid=1024');
  assert.equal(byFid?.kind, 'forum');
  assert.equal(byFid?.fid, 1024);
});

test('parses /f?kz=... and /mo/q/m?kz=...', () => {
  assert.deepEqual(parseTiebaLink('https://tieba.baidu.com/f?kz=24680'), {
    kind: 'thread',
    tid: 24680,
    rawUrl: 'https://tieba.baidu.com/f?kz=24680',
  });
  assert.deepEqual(parseTiebaLink('https://wapp.baidu.com/mo/q/m?kz=13579&pid=22'), {
    kind: 'thread',
    tid: 13579,
    pid: 22,
    rawUrl: 'https://wapp.baidu.com/mo/q/m?kz=13579&pid=22',
  });
});

test('parses user profile links (/home/main and /i/<id>)', () => {
  const home = parseTiebaLink('https://tieba.baidu.com/home/main?id=tb.1.abc123.xyz&un=Alice');
  assert.deepEqual(home, {
    kind: 'user',
    portrait: 'tb.1.abc123.xyz',
    username: 'Alice',
    rawUrl: 'https://tieba.baidu.com/home/main?id=tb.1.abc123.xyz&un=Alice',
  });

  const byUid = parseTiebaLink('https://tieba.baidu.com/home/main?tieba_uid=9001&uid=42');
  assert.equal(byUid?.kind, 'user');
  assert.equal(byUid?.tiebaUid, '9001');
  assert.equal(byUid?.uid, '42');

  const shortUser = parseTiebaLink('https://tieba.baidu.com/i/tb.1.short');
  assert.equal(shortUser?.kind, 'user');
  assert.equal(shortUser?.portrait, 'tb.1.short');
});

test('parses hottopic links', () => {
  const topic = parseTiebaLink(
    'https://tieba.baidu.com/hottopic/browse/hottopic?topic_id=777&topic_name=%E6%98%A5%E8%8A%82%E6%91%84%E5%BD%B1',
  );
  assert.deepEqual(topic, {
    kind: 'hottopic',
    topicName: '春节摄影',
    topicId: 777,
    rawUrl:
      'https://tieba.baidu.com/hottopic/browse/hottopic?topic_id=777&topic_name=%E6%98%A5%E8%8A%82%E6%91%84%E5%BD%B1',
  });

  const detail = parseTiebaLink('https://tieba.baidu.com/hottopic/detail/999');
  assert.equal(detail?.kind, 'hottopic');
  assert.equal(detail?.topicId, 999);
});

test('parses search links (/f/search/res?qw=...)', () => {
  const search = parseTiebaLink(
    'https://tieba.baidu.com/f/search/res?qw=%E9%95%9C%E5%A4%B4&kw=%C9%E3%D3%B0',
  );
  assert.deepEqual(search, {
    kind: 'search',
    query: '镜头',
    forumName: '摄影',
    rawUrl: 'https://tieba.baidu.com/f/search/res?qw=%E9%95%9C%E5%A4%B4&kw=%C9%E3%D3%B0',
  });
});

test('unwraps jump2.bdimg.com / jump.bdimg.com safecheck URLs locally', () => {
  const inner = encodeURIComponent('https://tieba.baidu.com/p/444555?pid=666');
  const parsed = parseTiebaLink(`https://jump2.bdimg.com/safecheck/index?url=${inner}`);
  assert.equal(parsed?.kind, 'thread');
  assert.equal(parsed?.tid, 444555);
  assert.equal(parsed?.pid, 666);

  const jump1 = parseTiebaLink(`https://jump.bdimg.com/safecheck/index?url=${encodeURIComponent('https://tieba.baidu.com/f?kw=%C9%E3%D3%B0')}`);
  assert.equal(jump1?.kind, 'forum');
  assert.equal(jump1?.kw, '摄影');
});

test('unwraps tieba.baidu.com/mo/q/checkurl locally', () => {
  const inner = encodeURIComponent('https://tieba.baidu.com/p/314159');
  const parsed = parseTiebaLink(`https://tieba.baidu.com/mo/q/checkurl?url=${inner}`);
  assert.equal(parsed?.kind, 'thread');
  assert.equal(parsed?.tid, 314159);
});

test('rejects non-Tieba and javascript: URLs inside safecheck', () => {
  assert.equal(
    parseTiebaLink(`https://jump2.bdimg.com/safecheck/index?url=${encodeURIComponent('https://evil.example.com/p/1')}`),
    null,
  );
  assert.equal(
    parseTiebaLink(`https://jump2.bdimg.com/safecheck/index?url=${encodeURIComponent('javascript:alert(1)')}`),
    null,
  );
});

test('parses com.baidu.tieba:// unidispatch routes', () => {
  const pb = parseTiebaLink('com.baidu.tieba://unidispatch/pb?tid=112233&pid=4455&cid=66&see_lz=1');
  assert.equal(pb?.kind, 'thread');
  assert.equal(pb?.tid, 112233);
  assert.equal(pb?.pid, 4455);
  assert.equal(pb?.cid, 66);
  assert.equal(pb?.seeLz, true);

  const frs = parseTiebaLink('com.baidu.tieba://unidispatch/frs?kw=%C9%E3%D3%B0&tab=good');
  assert.equal(frs?.kind, 'forum');
  assert.equal(frs?.kw, '摄影');
  assert.equal(frs?.tab, 'good');

  const uc = parseTiebaLink('com.baidu.tieba://unidispatch/usercenter?portrait=tb.1.demo&un=Bob');
  assert.equal(uc?.kind, 'user');
  assert.equal(uc?.portrait, 'tb.1.demo');
  assert.equal(uc?.username, 'Bob');

  const search = parseTiebaLink('com.baidu.tieba://unidispatch/search?qw=hello&kw=android');
  assert.equal(search?.kind, 'search');
  assert.equal(search?.query, 'hello');
  assert.equal(search?.forumName, 'android');
});

test('parses com.baidu.tieba:// with nested URL-encoded JSON obj_param2', () => {
  const objParam2 = encodeURIComponent(JSON.stringify({ tid: 778899, pid: 1234, see_lz: 1 }));
  const url = `com.baidu.tieba://unidispatch/pb?obj_param2=${objParam2}`;
  const parsed = parseTiebaLink(url);
  assert.equal(parsed?.kind, 'thread');
  assert.equal(parsed?.tid, 778899);
  assert.equal(parsed?.pid, 1234);
  assert.equal(parsed?.seeLz, true);
});

test('parses com.baidu.tieba:// with nested URL-encoded extra query string', () => {
  const extra = encodeURIComponent('kw=%C9%E3%D3%B0&tab=good');
  const parsed = parseTiebaLink(`com.baidu.tieba://unidispatch/frs?extra=${extra}`);
  assert.equal(parsed?.kind, 'forum');
  assert.equal(parsed?.kw, '摄影');
  assert.equal(parsed?.tab, 'good');
});

test('parses tbopen:// wrapper schemes', () => {
  const wrapped = encodeURIComponent('https://tieba.baidu.com/p/654321?pid=11');
  const parsed1 = parseTiebaLink(`tbopen://m.tieba.com/open?h5Url=${wrapped}`);
  assert.equal(parsed1?.kind, 'thread');
  assert.equal(parsed1?.tid, 654321);
  assert.equal(parsed1?.pid, 11);

  const parsed2 = parseTiebaLink('tbopen://m.tieba.baidu.com/p/998877');
  assert.equal(parsed2?.kind, 'thread');
  assert.equal(parsed2?.tid, 998877);
});

test('parses tieba:// and tiebaprime:// custom schemes', () => {
  assert.equal(parseTiebaLink('tieba://p/1234')?.tid, 1234);
  const prime = parseTiebaLink('tiebaprime://open?kind=forum&kw=%E6%91%84%E5%BD%B1&tab=good');
  assert.equal(prime?.kind, 'forum');
  assert.equal(prime?.kw, '摄影');
  assert.equal(prime?.tab, 'good');

  const primeWrapped = parseTiebaLink(
    `tiebaprime://open?url=${encodeURIComponent('https://tieba.baidu.com/p/4321')}`,
  );
  assert.equal(primeWrapped?.kind, 'thread');
  assert.equal(primeWrapped?.tid, 4321);
});

test('parses Tieba Prime resource links with the type in the host or path', () => {
  for (const prefix of ['tiebaprime://', 'tiebaprime:///']) {
    for (const [path, expected] of [
      ['forum/steam', { kind: 'forum', kw: 'steam' }],
      ['thread/9000000001', { kind: 'thread', tid: 9000000001 }],
      ['user/test', { kind: 'user', username: 'test' }],
      ['forum/%E6%91%84%E5%BD%B1?tab=good', { kind: 'forum', kw: '摄影', tab: 'good' }],
      ['thread/%39000000001?pid=12#12_34', { kind: 'thread', tid: 9000000001, pid: 12, cid: 34 }],
      ['user/Alice+%26Bob?tieba_uid=42', { kind: 'user', username: 'Alice+&Bob', tiebaUid: '42' }],
    ]) {
      const rawUrl = prefix + path;
      assert.deepEqual(parseTiebaLink(rawUrl), { ...expected, rawUrl });
    }
  }
  assert.equal(parseTiebaLink('tiebaprime://thread/9000000001abc'), null);
});

test('detects shortlinks and opaque c.tieba.baidu.com redirects for remote resolve', () => {
  for (const url of [
    'https://dwz.cn/AbCd1234',
    'https://mr.baidu.com/r/1abc2def',
    'https://mbd.baidu.com/newspage/data/landingsuper?context=abc',
    'https://tb.cn/h.5xYz',
    'https://c.tieba.baidu.com/c/s/share/opaque123',
  ]) {
    const parsed = parseTiebaLink(url);
    assert.equal(parsed?.kind, 'shortlink', `expected shortlink for ${url}`);
    assert.equal(needsRemoteResolve(url), true, `expected needsRemoteResolve=true for ${url}`);
    assert.equal(isTiebaLink(url), true);
  }
  assert.equal(needsRemoteResolve('https://tieba.baidu.com/p/123456'), false);
});

test('extracts Tieba links from mixed share text and口令 with punctuation', () => {
  const share1 = '【摄影吧】快来看看这个帖子 https://tieba.baidu.com/p/123456?pid=789，复制这段话打开贴吧！';
  const r1 = parseTiebaLink(share1);
  assert.equal(r1?.kind, 'thread');
  assert.equal(r1?.tid, 123456);
  assert.equal(r1?.pid, 789);

  const share2 = '复制口令打开贴吧 ￥abc123￥ https://mr.baidu.com/r/xyz987。';
  const r2 = parseTiebaLink(share2);
  assert.equal(r2?.kind, 'shortlink');
  assert.equal(r2?.url, 'https://mr.baidu.com/r/xyz987');

  const share3 = '快去围观 tieba.baidu.com/f?kw=%C9%E3%D3%B0（超好看）';
  const r3 = parseTiebaLink(share3);
  assert.equal(r3?.kind, 'forum');
  assert.equal(r3?.kw, '摄影');
});

test('extracts app scheme embedded in mixed share text', () => {
  const text = '点击直达：com.baidu.tieba://unidispatch/pb?tid=567890&see_lz=1！';
  const parsed = parseTiebaLink(text);
  assert.equal(parsed?.kind, 'thread');
  assert.equal(parsed?.tid, 567890);
  assert.equal(parsed?.seeLz, true);
});

test('rejects dangerous schemes and ordinary non-link text', () => {
  for (const bad of [
    '',
    '   ',
    '摄影吧怎么拍夜景',
    '123456',
    'javascript:alert(1)',
    'JaVaScRiPt:alert(document.cookie)',
    'java\tscript:alert(1)',
    'data:text/html,<script>alert(1)</script>',
    'file:///etc/passwd',
    'vbscript:msgbox(1)',
    'https://evil.example.com/p/123456',
    'https://tieba.baidu.com.evil.com/p/123456',
    'https://github.com/openai/openai-cookbook',
    '复制这段口令打开贴吧 ￥没有链接￥',
  ]) {
    assert.equal(parseTiebaLink(bad), null, `expected null for ${JSON.stringify(bad)}`);
    assert.equal(isTiebaLink(bad), false);
    assert.equal(needsRemoteResolve(bad), false);
  }
});

test('describeParsedTiebaTarget produces clear Chinese action labels', () => {
  assert.match(
    describeParsedTiebaTarget(parseTiebaLink('https://tieba.baidu.com/p/123456')).label,
    /贴子 #123456/,
  );
  assert.match(
    describeParsedTiebaTarget(parseTiebaLink('https://tieba.baidu.com/f?kw=%C9%E3%D3%B0&tab=good')).label,
    /摄影吧（精品）/,
  );
  assert.match(
    describeParsedTiebaTarget(parseTiebaLink('https://tieba.baidu.com/home/main?id=tb.1.x&un=Alice')).label,
    /用户主页/,
  );
});

test('static wiring check for deep-link bridge, interception, search bar, settings, and clipboard pill', () => {
  const bridge = readSrc('lib/mobile-bridge.ts');
  assert.match(bridge, /consumePendingDeepLink\(\): string \| null/);
  assert.match(bridge, /openAppLinksSettings\(\): boolean/);
  assert.match(bridge, /open_app_links_settings/);
  assert.match(bridge, /tieba-prime:deeplink/);

  const app = readSrc('App.svelte');
  assert.match(app, /mobile\.consumePendingDeepLink\(\)/);
  assert.match(app, /extractWebDeepLink\(window\.location\)/);
  assert.match(app, /ClipboardLinkPill/);

  const richText = readSrc('lib/components/browse/RichText.svelte');
  assert.match(richText, /isPrimaryUnmodifiedClick/);
  assert.match(richText, /openTiebaLink/);

  const mdText = readSrc('lib/components/assistant/MarkdownText.svelte');
  assert.match(mdText, /isPrimaryUnmodifiedClick/);
  assert.match(mdText, /openTiebaLink/);

  const searchHeader = readSrc('lib/components/search/SearchBarHeader.svelte');
  assert.match(searchHeader, /search-smart-link-pill/);
  assert.match(searchHeader, /parseTiebaLink/);

  const uiStore = readSrc('lib/stores/ui.svelte.ts');
  assert.match(uiStore, /ui\.clipboardLinkSniff/);

  const connectionSettings = readSrc('lib/components/settings/ConnectionSection.svelte');
  assert.match(connectionSettings, /剪贴板贴吧链接提示/);
  assert.match(connectionSettings, /默认打开贴吧链接/);
  assert.match(connectionSettings, /openAppLinksSettings/);

  const pill = readSrc('lib/components/ui/ClipboardLinkPill.svelte');
  assert.match(pill, /visibilitychange/);
  assert.match(pill, /navigator\.clipboard\?\.readText/);
  assert.match(pill, /6_000/);

  const linksApi = readSrc('lib/api/links.ts');
  assert.match(linksApi, /\/api\/links\/resolve/);
});
