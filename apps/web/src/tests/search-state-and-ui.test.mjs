// 在 apps/web 下执行：node --test src/tests/search-state-and-ui.test.mjs
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

import {
  createInitialSearchBuckets,
  transitionSearchBuckets,
} from '../lib/utils/search-state.ts';

const root = fileURLToPath(new URL('../..', import.meta.url));
const readSrc = (rel) => readFileSync(join(root, 'src', rel), 'utf8');

test('搜索页提交新关键词时立刻递增版本号并清空旧结果（含 51 条旧用户列表场景）', () => {
  const s0 = createInitialSearchBuckets();
  const s1 = transitionSearchBuckets(s0, '星海漫游者', true);
  assert.equal(s1.activeQuery, '星海漫游者');
  assert.equal(s1.userSeq, 1);
  assert.equal(s1.usersLoading, true);
  assert.equal(s1.usersLoaded, false);

  // 模拟第一轮查询回包：人 51 条、吧 2 条、贴 20 条
  const populated = {
    ...s1,
    forumItems: [{ fid: 1 }, { fid: 2 }],
    forumsLoading: false,
    forumsLoaded: true,
    postItems: [{ key: 'p1' }],
    postPage: 2,
    postHasMore: true,
    postsLoading: false,
    postsLoaded: true,
    userItems: Array.from({ length: 51 }, (_, i) => ({ portrait: `u${i}` })),
    usersLoading: false,
    usersLoaded: true,
  };

  // 用户留在「人」标签且挂着吧内范围，输入新词「测试用户乙」并提交
  const s2 = transitionSearchBuckets(populated, '测试用户乙', true);
  assert.equal(s2.activeQuery, '测试用户乙');
  assert.equal(s2.forumSeq, populated.forumSeq + 1);
  assert.equal(s2.postSeq, populated.postSeq + 1);
  assert.equal(s2.userSeq, populated.userSeq + 1);
  // 旧结果必须立即清空，绝不残留 51 条旧用户
  assert.deepEqual(s2.userItems, []);
  assert.deepEqual(s2.forumItems, []);
  assert.deepEqual(s2.postItems, []);
  assert.equal(s2.usersLoaded, false);
  assert.equal(s2.forumsLoaded, false);
  assert.equal(s2.postsLoaded, false);
  assert.equal(s2.usersLoading, true);
  assert.equal(s2.forumsLoading, true);
  assert.equal(s2.postsLoading, true);
  assert.equal(s2.postPage, 1);
  assert.equal(s2.postHasMore, false);

  // 清空搜索框
  const cleared = transitionSearchBuckets(s2, '', false);
  assert.equal(cleared.activeQuery, '');
  assert.equal(cleared.usersLoading, false);
  assert.equal(cleared.userSeq, s2.userSeq + 1);
});

test('avatarProxyUrl 在 size <= 96 复用 sm 秒开缓存，仅 > 96 切到 lg', () => {
  const linksSrc = readSrc('lib/utils/links.ts');
  assert.match(
    linksSrc,
    /const tier = size <= 96 \? 'sm' : 'lg';/,
    'avatarProxyUrl 必须对 <= 96px（含基本资料 84px 头像）复用 sm 缓存',
  );
  // 验证基本资料弹窗 84px 头像与 256px 大图预览调用保持正确分层
  const basicModalSrc = readSrc('lib/components/profile/UserBasicInfoModal.svelte');
  assert.match(basicModalSrc, /size=\{84\}/);
  assert.match(basicModalSrc, /avatarProxyUrl\(card\.avatar_url,\s*256\)/);
});

test('视觉与交互修复回归守卫', () => {
  // 1. 高危红按钮对比度与独立 disabled 态
  const css = readSrc('app.css');
  assert.match(css, /--danger:\s*#dc2626;/);
  assert.match(css, /--danger-hover:\s*#b91c1c;/);
  assert.match(css, /\.btn\.btn-danger\s*\{[\s\S]*color:\s*#ffffff;/);
  assert.match(css, /\.btn\.btn-danger:disabled\s*\{[\s\S]*opacity:\s*0\.45;/);

  // 4. Toast 不再使用 rounded-full 椭圆胶囊，且移动端安全置于底部不拦截底层点击、避让安全区与键盘
  const toasts = readSrc('lib/components/ui/Toasts.svelte');
  assert.doesNotMatch(toasts, /rounded-full/);
  assert.match(toasts, /rounded-\[14px\]/);
  assert.doesNotMatch(toasts, /max-md:top-\[calc\(env\(safe-area-inset-top/);
  assert.match(toasts, /pointer-events-none/);
  assert.match(toasts, /pointer-events-auto/);
  assert.match(toasts, /safe-area-inset-bottom/);
  assert.match(toasts, /--ime-inset/);
  assert.match(toasts, /max-md:w-\[calc\(100vw-2rem\)\]/);

  // 5. 吧主通知封面图未加载/失败时隐藏容器不留空白灰块
  const messages = [
    readSrc('lib/views/MessagesView.svelte'),
    readSrc('lib/components/messages/MessagesNoticeList.svelte'),
    readSrc('lib/components/messages/MessagesMentionReplyList.svelte'),
  ].join('\n');
  assert.match(messages, /noticeImageProxyUrl\(n\.cover_url\)/);
  assert.match(messages, /(?:hidden=\{!coverReady\}|loadedCovers\[n\.id\])/);
  assert.match(messages, /naturalWidth > 0/);
  assert.match(messages, /referrerpolicy="no-referrer"/);

  // 6. 回收站/黑名单 403 不误显示「回收站为空」
  const moreAdmin = readSrc('lib/components/forum/ForumMoreAdmin.svelte');
  assert.match(moreAdmin, /当前账号在本吧暂无查看权限/);
  assert.match(moreAdmin, /\{:else if recycleError\}/);
  assert.match(moreAdmin, /\{:else if blacklistError\}/);

  // 7. 帖子第 1 页空回复显示友好空态提示，规则高级页移动端隐藏重复返回按钮
  const threadView = [
    readSrc('lib/views/ThreadView.svelte'),
    readSrc('lib/components/thread/ThreadPostList.svelte'),
  ].join('\n');
  assert.match(threadView, /page > 1 \? '这一页没有内容' : '暂无回复，抢个沙发吧'/);
  const rulesAdv = readSrc('lib/views/RulesAdvancedView.svelte');
  assert.match(rulesAdv, /max-md:hidden"[\s\S]*?data-testid="rules-advanced-back"/);
});
