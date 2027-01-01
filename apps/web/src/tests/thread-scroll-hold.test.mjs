// 在 apps/web 下执行 node --test src/tests/thread-scroll-hold.test.mjs
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { transformWithEsbuild } from 'vite';

const read = (path) => readFileSync(new URL(path, import.meta.url), 'utf8');

const helpers = read('../lib/components/thread/thread-helpers.ts');
const source = helpers.slice(helpers.indexOf('export function watchScrollMoved'));
const { code } = await transformWithEsbuild(source, 'watch.ts');
const { watchScrollMoved } = await import(`data:text/javascript,${encodeURIComponent(code)}`);

test('加载期间读者往下滚过，回包后判定为已挪动', () => {
  const el = { scrollTop: 0 };
  const moved = watchScrollMoved(() => el);
  el.scrollTop = 640;
  assert.equal(moved(), true);
});

test('切页后读者没动，仍判定可以回顶', () => {
  const el = { scrollTop: 2400 };
  const moved = watchScrollMoved(() => el);
  assert.equal(moved(), false);
  el.scrollTop = 2400.5; // 缩放下的亚像素误差
  assert.equal(moved(), false);
});

test('滚动容器尚未挂载时不误判', () => {
  assert.equal(watchScrollMoved(() => undefined)(), false);
});

test('ThreadView 网络与存档两条回包路径都先判断、再替换内容', () => {
  const view = read('../lib/views/ThreadView.svelte');
  const load = view.slice(view.indexOf('async function load('), view.indexOf('async function syncArchiveNow'));
  assert.match(load, /!scrollMoved\(\);[\s\S]*detail = result;/);
  assert.match(load, /!scrollMoved\(\);\s*detail = archived\.detail;/);
  assert.equal(load.match(/if \(toTop && mine === seq\) scroller\?\.scrollTo\(0, 0\);/g)?.length, 2);
  assert.doesNotMatch(load, /if \(top && !painted\) scroller/);
});
