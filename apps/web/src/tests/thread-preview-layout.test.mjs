// 在 apps/web 下执行：node --test src/tests/thread-preview-layout.test.mjs
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const webSrc = path.resolve(__dirname, '..');
const read = (rel) => fs.readFileSync(path.join(webSrc, rel), 'utf8');

test('ThreadView 预览态与完成态共享单一统一 OP DOM 树，避免卸载重建', () => {
  const threadView = [
    read('lib/views/ThreadView.svelte'),
    read('lib/components/thread/ThreadOpSection.svelte'),
    read('lib/components/thread/ThreadPostList.svelte'),
    read('lib/components/thread/ThreadRepliesBar.svelte'),
    read('lib/components/thread/thread-seed.ts'),
  ].join('\n');
  assert.equal(
    (threadView.match(/<section[\s\S]*?data-testid=\{thread \? 'thread-op-section' : 'thread-op-preview'\}/g) ?? []).length,
    1,
    '主楼 section 必须只有单一统一节点，通过 data-testid 动态切换',
  );
  assert.doesNotMatch(threadView, /data-testid="thread-op-preview"/);
  assert.doesNotMatch(threadView, /bg-canvas/);
  assert.match(threadView, /!ui\.mobile \|\| opDisplayIsGood \|\| opDisplayIsTop \|\| (?:offlineSnapshot|hasOfflineSnapshot)/);
  assert.match(threadView, /<AuthorAvatar author=\{opDisplayAuthor\} size=\{38\} \/>/);
  assert.match(threadView, /min-h-4 flex-wrap items-center gap-x-1\.5 text-\[11px\] leading-4/);
  assert.match(threadView, /<ImageGrid images=\{opDisplayImages\} eager \/>/);
  assert.match(threadView, /read mt-2\.5 text-\[length:var\(--read-body-size,13\.5px\)\] leading-\[var\(--read-line-height,1\.55\)\] text-ink/);
  assert.doesNotMatch(threadView, /linkify=\{false\}/);
  assert.match(threadView, /bg-sunken\/85/);
  assert.match(threadView, /bind:this=\{repliesEl\}[\s\S]*?min-h-9 flex-nowrap/);
  const repliesBar = read('lib/components/thread/ThreadRepliesBar.svelte');
  assert.match(repliesBar, /data-testid="thread-tab-all"/);
  assert.match(repliesBar, /data-testid="thread-tab-lz"/);
  assert.match(repliesBar, /thread-sort-hot/);
  assert.match(repliesBar, /thread-sort-asc/);
  assert.match(repliesBar, /thread-sort-desc/);
  assert.doesNotMatch(threadView, /min-h-11 items-center justify-between gap-2 border-y border-line bg-panel px-5 py-1\.5/);
});

test('Picture 与 ImageGrid 支持 eager 解码、缓存直出和无缝底图占位，杜绝换图闪白塌缩', () => {
  const picture = read('lib/components/ui/Picture.svelte');
  const grid = read('lib/components/browse/ImageGrid.svelte');
  assert.match(picture, /eager\?: boolean/);
  assert.match(picture, /lastLoadedUrl/);
  assert.match(picture, /underlayUrl/);
  assert.match(picture, /(?:imgEl|el)\.complete\s*&&\s*(?:imgEl|el)\.naturalWidth > 0/);
  assert.match(picture, /!loaded && !sized && !cover && !underlayUrl \? 'min-h-32 min-w-48'/);
  assert.match(picture, /relative block transition-opacity/);
  assert.match(grid, /eager\?: boolean/);
  assert.match(grid, /<Picture cover \{eager\}/);
  assert.match(grid, /leading-none whitespace-normal/);
  const threadView = [
    read('lib/views/ThreadView.svelte'),
    read('lib/components/thread/ThreadOpSection.svelte'),
    read('lib/components/thread/ThreadPostList.svelte'),
    read('lib/components/thread/thread-seed.ts'),
  ].join('\n');
  assert.doesNotMatch(threadView, /class="read mt-2\.5[^"]*"[\s\S]{0,280}<ImageGrid/);
});

test('swrCache 与列表入口完整透传贴吧头像、置顶/精华、等级/IP、浏览量与配图', () => {
  const swr = read('lib/stores/swr-cache.ts');
  const threadRow = read('lib/components/browse/ThreadRow.svelte');
  const homeView = read('lib/views/HomeView.svelte');
  const feed = read('lib/components/browse/Feed.svelte');

  for (const field of [
    'forum_avatar?: string',
    'author_level?: number',
    'author_ip?: string',
    'view_num?: number',
    'is_good?: boolean',
    'is_top?: boolean',
    'images?: MediaItem[]',
  ]) {
    assert.ok(swr.includes(field), `ThreadPreviewSeed 缺少字段: ${field}`);
  }
  assert.match(swr, /\.filter\(\(\[, value\]\) => value !== undefined\)/);

  for (const [name, src] of [
    ['ThreadRow', threadRow],
    ['HomeView', homeView],
    ['Feed', feed],
  ]) {
    assert.match(src, /forum_avatar:/, `${name} 应透传 forum_avatar`);
    assert.match(src, /view_num:/, `${name} 应透传 view_num`);
    assert.match(src, /is_good:/, `${name} 应透传 is_good`);
    assert.match(src, /images:/, `${name} 应透传 images`);
  }
  assert.match(threadRow, /author_level:/);
  assert.match(threadRow, /author_ip:/);
  assert.match(feed, /data\.seedThread\(thread\)/);
  assert.match(homeView, /swrCache\.seedForumPreview\(/);
});
