// 在 apps/web 下执行：node --test src/tests/invisible-nickname.test.mjs
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

import {
  cleanRealUserName,
  displayName,
  formatInvisibleCodepoints,
  hasInvisibleNickname,
  isVisuallyBlankName,
} from '../lib/utils/format.ts';

const root = fileURLToPath(new URL('../..', import.meta.url));
const readSrc = (rel) => readFileSync(join(root, 'src', rel), 'utf8');

const DEMO_PORTRAIT = 'tb.1.deadbeef.DemoPortrait00001';

test('isVisuallyBlankName 识别变体选择符、零宽字符、盲文/韩文填充空白与控制符', () => {
  assert.equal(isVisuallyBlankName(''), true);
  assert.equal(isVisuallyBlankName(null), true);
  assert.equal(isVisuallyBlankName(undefined), true);
  assert.equal(isVisuallyBlankName('   \t\n '), true);
  assert.equal(isVisuallyBlankName('\uFE01\uFE0F\uFE0E\uFE0F'), true);
  assert.equal(isVisuallyBlankName('\u200B\u2800'), true);
  assert.equal(isVisuallyBlankName('\u200C\u200D\u200E\u200F\u202A\u202E\u2060\u206F\uFEFF'), true);
  assert.equal(isVisuallyBlankName('\u034F\u180E\u3164\uFFA0\u00AD'), true);
  assert.equal(isVisuallyBlankName('\u{E0100}\u{E01EF}'), true);
  assert.equal(isVisuallyBlankName('\u0000\u001F\u007F'), true);

  assert.equal(isVisuallyBlankName('示例用户'), false);
  assert.equal(isVisuallyBlankName('\u200B示例用户\uFE0F'), false);
  assert.equal(isVisuallyBlankName('demo_user'), false);
});

test('cleanRealUserName 清洗空串、占位符 "-"/"—" 与视觉空白', () => {
  assert.equal(cleanRealUserName('-'), '');
  assert.equal(cleanRealUserName(' - '), '');
  assert.equal(cleanRealUserName('—'), '');
  assert.equal(cleanRealUserName(''), '');
  assert.equal(cleanRealUserName(null), '');
  assert.equal(cleanRealUserName(undefined), '');
  assert.equal(cleanRealUserName('\u200B\u2800'), '');
  assert.equal(cleanRealUserName('  demo_user  '), 'demo_user');
});

test('formatInvisibleCodepoints 输出规范码点摘要且最多展示前 6 个', () => {
  assert.equal(formatInvisibleCodepoints('\uFE01\uFE0F\uFE0E\uFE0F'), 'U+FE01 U+FE0F U+FE0E U+FE0F');
  assert.equal(formatInvisibleCodepoints('\u200B\u2800'), 'U+200B U+2800');
  assert.equal(formatInvisibleCodepoints('\u{E0100}'), 'U+E0100');
  assert.equal(
    formatInvisibleCodepoints('\uFE00\uFE01\uFE02\uFE03\uFE04\uFE05\uFE06\uFE07'),
    'U+FE00 U+FE01 U+FE02 U+FE03 U+FE04 U+FE05 …',
  );
  assert.equal(formatInvisibleCodepoints(''), '');
});

test('hasInvisibleNickname 与 displayName 按真名 -> ID -> portrait 顺序回退', () => {
  // 正常用户
  const normal = { nick_name: '示例用户', user_name: 'demo_user', portrait: DEMO_PORTRAIT };
  assert.equal(hasInvisibleNickname(normal), false);
  assert.equal(displayName(normal), '示例用户');

  // 隐形昵称 + 有效真实用户名
  const withRealName = {
    nick_name: '\uFE01\uFE0F\uFE0E\uFE0F',
    user_name: 'demo_user',
    tieba_uid: 123456,
    user_id: 987654,
    portrait: DEMO_PORTRAIT,
  };
  assert.equal(hasInvisibleNickname(withRealName), true);
  assert.equal(displayName(withRealName), 'demo_user');

  // 隐形昵称 + 用户名是 "-" + 有 tieba_uid
  const withTiebaUid = {
    nick_name: '\u200B\u2800',
    user_name: '-',
    tieba_uid: 223344,
    user_id: 998877,
    portrait: DEMO_PORTRAIT,
  };
  assert.equal(hasInvisibleNickname(withTiebaUid), true);
  assert.equal(displayName(withTiebaUid), '隐形昵称 · ID 223344');

  // 隐形昵称 + 用户名是 "-" + 无 tieba_uid 有 user_id
  const withUserId = {
    name_show: '\uFE01\uFE0F\uFE0E\uFE0F',
    user_name: '-',
    tieba_uid: 0,
    user_id: 998877,
    portrait: DEMO_PORTRAIT,
  };
  assert.equal(hasInvisibleNickname(withUserId), true);
  assert.equal(displayName(withUserId), '隐形昵称 · ID 998877');

  // 隐形昵称 + 无真名无 ID -> portrait 前 8 位
  const withPortraitOnly = {
    nick_name: '\uFE01\uFE0F\uFE0E\uFE0F',
    user_name: '-',
    tieba_uid: 0,
    user_id: 0,
    portrait: `${DEMO_PORTRAIT}?t=1700000000`,
  };
  assert.equal(hasInvisibleNickname(withPortraitOnly), true);
  assert.equal(displayName(withPortraitOnly), `隐形昵称 · ${DEMO_PORTRAIT.slice(0, 8)}`);

  // 完全空白字符串不算“隐形昵称”
  const emptyNick = { nick_name: '', user_name: '-', portrait: DEMO_PORTRAIT };
  assert.equal(hasInvisibleNickname(emptyNick), false);
  assert.equal(displayName(emptyNick), `用户 ${DEMO_PORTRAIT.slice(-6)}`);

  // 极端情况：隐形昵称且无任何标识
  assert.equal(displayName({ nick_name: '\u200B', user_name: '-' }), '隐形昵称');
});

test('静态校验相关组件安全接入且无 {@html} 或原生弹窗', () => {
  const files = [
    'lib/components/profile/UserBasicInfoModal.svelte',
    'lib/components/profile/ProfileDrawer.svelte',
    'lib/components/profile/ProfileHeader.svelte',
    'lib/components/profile/ProfilePostsPane.svelte',
    'lib/components/profile/ProfileRelationsPane.svelte',
    'lib/components/profile/ProfileDmPane.svelte',
    'lib/components/profile/profile-helpers.ts',
    'lib/components/browse/ThreadRow.svelte',
    'lib/components/browse/UserTag.svelte',
    'lib/components/browse/PostCard.svelte',
    'lib/components/browse/FloorCommentsSheet.svelte',
    'lib/views/SearchView.svelte',
    'lib/views/HomeView.svelte',
    'lib/components/home/HomeFeedCard.svelte',
    'lib/views/ThreadView.svelte',
    'lib/components/thread/ThreadHeader.svelte',
    'lib/components/thread/ThreadOpSection.svelte',
  ];

  for (const rel of files) {
    const src = readSrc(rel);
    assert.ok(!src.includes('{@html'), `${rel} 不得包含 {@html`);
    assert.ok(!/\b(window\.)?(alert|confirm|prompt)\s*\(/.test(src), `${rel} 不得调用原生弹窗`);
  }

  const basicModal = readSrc('lib/components/profile/UserBasicInfoModal.svelte');
  assert.match(basicModal, /cleanRealUserName/);
  assert.match(basicModal, /未设置（支持按用户标识直封）/);
  assert.match(basicModal, /【隐形空白字符】/);
  assert.match(basicModal, /formatInvisibleCodepoints/);
  assert.match(basicModal, /known_aliases/);
  assert.match(basicModal, /曾用名/);

  const profileDrawer = [
    readSrc('lib/components/profile/ProfileDrawer.svelte'),
    readSrc('lib/components/profile/ProfileHeader.svelte'),
    readSrc('lib/components/profile/ProfilePostsPane.svelte'),
    readSrc('lib/components/profile/profile-helpers.ts'),
  ].join('\n');
  assert.match(profileDrawer, /hasInvisibleNickname/);
  assert.match(profileDrawer, /profile-invisible-name-badge/);
  assert.match(profileDrawer, /隐藏了主页动态，以下为检索到的公开足迹/);
  assert.match(profileDrawer, /隐藏了主页动态，暂未检索到公开足迹/);

  const threadRow = readSrc('lib/components/browse/ThreadRow.svelte');
  assert.match(threadRow, /displayName\(thread\.author\)/);
  assert.match(threadRow, /UserTag/);

  const userTag = readSrc('lib/components/browse/UserTag.svelte');
  assert.match(userTag, /hasInvisibleNickname\(author\)/);
  assert.match(userTag, /隐形昵称/);

  const postCard = readSrc('lib/components/browse/PostCard.svelte');
  assert.match(postCard, /hasInvisibleNickname\(author\)/);
  assert.match(postCard, /hasInvisibleNickname\(comment\.author\)/);
  assert.match(postCard, /隐形昵称/);
});
