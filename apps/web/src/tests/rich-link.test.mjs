// 在 apps/web 下执行：node --test src/tests/rich-link.test.mjs
import assert from 'node:assert/strict';
import test from 'node:test';

import { createTitleResolver, describeLink, linkify } from '../lib/utils/rich-link.ts';
import { isTiebaLink, parseTiebaLink } from '../lib/utils/tieba-link.ts';

const links = (text) => linkify(text).filter((p) => p.href);
const view = (text) => {
  const [part] = links(text);
  return describeLink(parseTiebaLink(part.href), part.text, part.label);
};

test('裸帖子链接走站内并按 tid 补标题', () => {
  assert.deepEqual(view('看 https://tieba.baidu.com/p/123456'), {
    kind: 'thread',
    text: '贴子 #123456',
    lookupTid: 123456,
  });
  assert.equal(view('看tieba.baidu.com/p/123456').lookupTid, 123456);
  assert.equal(view('https://tieba.baidu.com/p/123456?pid=7&share=9001#7').lookupTid, 123456);
});

test('贴吧链接显示吧名，含未编码中文与楼中楼前缀', () => {
  assert.equal(view('https://tieba.baidu.com/f?kw=steam').text, 'steam吧');
  assert.equal(view('回复 某人：去 https://tieba.baidu.com/f?kw=原神&ie=utf-8 看').text, '原神吧');
  assert.equal(view('https://tieba.baidu.com/f?ie=utf-8&kw=%E5%8E%9F%E7%A5%9E').text, '原神吧');
  assert.equal(view('https://tieba.baidu.com/home/main?un=abc').text, '@abc');
});

test('自带标题直接展示，泛化标题改为补查', () => {
  const parts = linkify('推荐 \u2063好贴(必看) (https://tieba.baidu.com/p/1) 。');
  assert.deepEqual(parts.map((p) => p.label ?? p.text), ['推荐 ', '好贴(必看)', ' 。']);
  assert.equal(view('\u2063好贴 (https://tieba.baidu.com/p/1)').text, '好贴');
  assert.equal(view('网页链接 (https://tieba.baidu.com/p/1)').lookupTid, 1);
  assert.equal(view('\u2063网页链接 (https://tieba.baidu.com/p/1)').lookupTid, 1);
});

test('站外链接保持外部打开', () => {
  for (const href of ['https://github.com/a/b', 'https://www.bilibili.com/video/BV1', 'https://example.org/?u=tieba.baidu.com/p/1']) {
    const [part] = links(href);
    assert.equal(part.href, href);
    assert.equal(isTiebaLink(part.href), false);
    assert.equal(describeLink(parseTiebaLink(part.href), part.text), null);
  }
  assert.equal(links('evil-tieba.baidu.com/p/1').length, 0);
});

test('标题解析：在途去重与缓存', async () => {
  let calls = 0;
  const resolver = createTitleResolver(async (tid) => {
    calls += 1;
    return `标题${tid}`;
  });
  assert.deepEqual(await Promise.all([resolver.resolve(1), resolver.resolve(1)]), ['标题1', '标题1']);
  assert.equal(await resolver.resolve(1), '标题1');
  assert.equal(resolver.peek(1), '标题1');
  assert.equal(calls, 1);
});

test('标题解析：失败回退且冷却期内不重试', async () => {
  let calls = 0;
  let time = 0;
  const resolver = createTitleResolver(
    async () => {
      calls += 1;
      throw new Error('gone');
    },
    { now: () => time, failureTtlMs: 100 },
  );
  assert.equal(await resolver.resolve(1), null);
  assert.equal(await resolver.resolve(1), null);
  assert.equal(calls, 1);
  time = 101;
  await resolver.resolve(1);
  assert.equal(calls, 2);
});

test('标题解析：限制并发与时间窗总量', async () => {
  let active = 0;
  let peak = 0;
  let calls = 0;
  const resolver = createTitleResolver(
    async () => {
      calls += 1;
      peak = Math.max(peak, ++active);
      await new Promise((r) => setTimeout(r, 5));
      active -= 1;
      return 't';
    },
    { concurrency: 2, maxPerWindow: 3 },
  );
  const results = await Promise.all([1, 2, 3, 4, 5].map((tid) => resolver.resolve(tid)));
  assert.equal(peak, 2);
  assert.equal(calls, 3);
  assert.deepEqual(results, ['t', 't', 't', null, null]);
});
