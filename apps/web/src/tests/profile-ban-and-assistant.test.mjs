// 在 apps/web 下执行：node --test src/tests/profile-ban-and-assistant.test.mjs
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { beforeEach, test } from 'node:test';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import { build } from 'vite';

const root = fileURLToPath(new URL('../..', import.meta.url));
const { output } = await build({
  root,
  configFile: false,
  base: './',
  logLevel: 'error',
  resolve: { alias: { $lib: root + '/src/lib' } },
  plugins: [
    svelte(),
    {
      name: 'profile-ban-assistant-test',
      resolveId: (id) => (id === 'test-entry' ? id : null),
      load: (id) =>
        id !== 'test-entry'
          ? null
          : `
        export { ui } from '$lib/stores/ui.svelte';
        export { data } from '$lib/stores/data.svelte';
        export { swrCache } from '$lib/stores/swr-cache';
        export {
          buildSeedCard,
          formatBlockDetailLine,
          formatBlockRemaining,
          isRawPortraitQuery,
        } from '$lib/components/profile/profile-helpers';
      `,
    },
  ],
  build: {
    write: false,
    target: 'esnext',
    rollupOptions: { input: 'test-entry', preserveEntrySignatures: 'strict' },
  },
});

globalThis.window = Object.assign(new EventTarget(), { innerWidth: 390, innerHeight: 844 });
globalThis.document = Object.assign(new EventTarget(), { visibilityState: 'visible' });

const {
  ui,
  data,
  swrCache,
  buildSeedCard,
  formatBlockDetailLine,
  formatBlockRemaining,
  isRawPortraitQuery,
} = await import('data:text/javascript;base64,' + Buffer.from(output[0].code).toString('base64'));

beforeEach(() => {
  ui.endSession();
  ui.width = 390;
  swrCache.clear();
});

test('封禁剩余时长按天/小时/分钟格式化，并在无秒级数据时回退剩余天数', () => {
  assert.equal(formatBlockRemaining({ block_remaining_secs: 89 * 86400 + 23 * 3600 + 120 }), '剩 89 天 23 小时');
  assert.equal(formatBlockRemaining({ block_remaining_secs: 3 * 86400 }), '剩 3 天');
  assert.equal(formatBlockRemaining({ block_remaining_secs: 5 * 3600 + 20 * 60 }), '剩 5 小时 20 分');
  assert.equal(formatBlockRemaining({ block_remaining_secs: 45 }), '剩 1 分钟');
  assert.equal(formatBlockRemaining({ block_remaining_secs: null, block_days_left: 10 }), '剩 10 天');
  assert.equal(formatBlockRemaining({ block_remaining_secs: null, block_days_left: null }), '');

  const line = formatBlockDetailLine({
    is_blocked: true,
    block_total_days: 90,
    block_remaining_secs: 89 * 86400 + 12 * 3600,
    block_days_left: 90,
    block_end_time: 1_800_000_000,
  });
  assert.ok(line && line.includes('当前已封 90 天') && line.includes('剩余 89 天 12 小时') && line.includes('解封'));
  assert.equal(formatBlockDetailLine({ is_blocked: false }), null);
});

test('切换资料页时立即更新 activeProfile，关闭或外部跳转时收起叠加抽屉并清空上下文', () => {
  ui.openProfile('tb.1.user_a');
  assert.equal(ui.activeProfile?.portrait, 'tb.1.user_a');
  assert.equal(ui.activeProfile?.display_name, 'tb.1.user_a');

  ui.openProfile('tb.1.self_user');
  assert.equal(ui.activeProfile?.portrait, 'tb.1.self_user');

  ui.assistantOpen = true;
  assert.equal(ui.profileQuery, 'tb.1.self_user');
  assert.equal(ui.activeProfile?.portrait, 'tb.1.self_user');

  ui.dismissForNavigation();
  assert.equal(ui.assistantOpen, false);
  assert.equal(ui.profileQuery, null);
  assert.equal(ui.activeProfile, null);
});

test('userSeed 与 swrCache 规范化 ?t= portrait、防止空值覆盖，并自动补齐头像避免闪现裸 tb.1 串', () => {
  data.seedUser({
    portrait: 'tb.1.abc123?t=1700000',
    nick_name: '我接下来要说',
    user_name: 'user_abc123',
  });

  // 去掉 ?t= 后与按 user_name 都能命中同一条缓存，且自动派生头像 URL
  const hitPlain = data.getUserSeed('tb.1.abc123');
  assert.equal(hitPlain?.nick_name, '我接下来要说');
  assert.ok(hitPlain?.avatar_url && hitPlain.avatar_url.includes('tb.1.abc123'));
  assert.equal(data.getUserSeed('user_abc123')?.nick_name, '我接下来要说');

  // 后续只带 portrait 的空字段 seed 不得覆盖已有昵称和头像
  data.seedUser({ portrait: 'tb.1.abc123', nick_name: '', avatar_url: '' });
  const afterEmpty = data.getUserSeed('tb.1.abc123?t=9999999');
  assert.equal(afterEmpty?.nick_name, '我接下来要说');
  assert.ok(afterEmpty?.avatar_url && afterEmpty.avatar_url.includes('tb.1.abc123'));

  // buildSeedCard 也会为 tb.1 portrait 自动兜底头像
  const card = buildSeedCard({ portrait: 'tb.1.xyz789', nick_name: '测试用户' });
  assert.ok(card.avatar_url.includes('tb.1.xyz789'));
  assert.equal(isRawPortraitQuery('tb.1.xyz789?t=123'), true);
  assert.equal(isRawPortraitQuery('我接下来要说'), false);

  // swrCache.setUser 按 portrait(去 ?t=) 与 user_name 双向建立缓存别名，并可联动失效
  swrCache.setUser('tb.1.abc123?t=111', {
    ...card,
    portrait: 'tb.1.abc123?t=222',
    user_name: 'user_abc123',
    nick_name: '我接下来要说',
  });
  assert.equal(swrCache.getUser('tb.1.abc123')?.nick_name, '我接下来要说');
  assert.equal(swrCache.getUser('user_abc123')?.nick_name, '我接下来要说');
  swrCache.invalidateUser('tb.1.abc123');
  assert.equal(swrCache.getUser('tb.1.abc123'), null);
  assert.equal(swrCache.getUser('user_abc123'), null);
});

test('资料页/关系子页/私信/本吧吧务管理/热议话题均具备 AI 助手入口，且全部资料入口复用 seedUser 缓存', () => {
  const mustHaveAssistant = [
    'src/lib/components/profile/ProfileHeader.svelte',
    'src/lib/components/profile/ProfileDmPane.svelte',
    'src/lib/components/profile/ProfileDrawer.svelte',
    'src/lib/views/ForumView.svelte',
    'src/lib/views/HotTopicView.svelte',
  ];
  for (const rel of mustHaveAssistant) {
    const src = readFileSync(new URL(`../../${rel}`, import.meta.url), 'utf8');
    assert.ok(src.includes('打开 AI 助手'), `${rel} 缺少打开 AI 助手入口`);
  }

  const mustSeedBeforeOpenProfile = [
    'src/lib/components/browse/ForumAppeals.svelte',
    'src/lib/components/browse/ForumBlocks.svelte',
    'src/lib/components/browse/ForumLogs.svelte',
    'src/lib/components/browse/UserTag.svelte',
    'src/lib/components/browse/PostCard.svelte',
    'src/lib/components/browse/FloorCommentsSheet.svelte',
    'src/lib/components/browse/content-menu.ts',
    'src/lib/components/overlays/DeleteDialog.svelte',
    'src/lib/components/settings/AuditSection.svelte',
    'src/lib/components/shell/CommandPalette.svelte',
    'src/lib/components/batch/BatchBanPane.svelte',
    'src/lib/components/batch/LoopBanPane.svelte',
    'src/lib/components/forum/ForumKeywords.svelte',
    'src/lib/views/InboxView.svelte',
    'src/lib/views/MineView.svelte',
  ];
  for (const rel of mustSeedBeforeOpenProfile) {
    const src = readFileSync(new URL(`../../${rel}`, import.meta.url), 'utf8');
    assert.ok(src.includes('seedUser('), `${rel} 打开资料页前未调用 seedUser 复用缓存`);
  }

  const profileHeader = readFileSync(
    new URL('../lib/components/profile/ProfileHeader.svelte', import.meta.url),
    'utf8',
  );
  assert.ok(profileHeader.includes('profile-name-skeleton'), 'ProfileHeader 缺少裸 portrait 骨架屏防闪烁');

  const historyCard = readFileSync(
    new URL('../lib/components/profile/HistoryAnalysisCard.svelte', import.meta.url),
    'utf8',
  );
  assert.equal(historyCard.includes('history-ask-assistant-btn'), false);
  assert.equal(historyCard.includes('history-quick-prompts'), false);
  assert.equal(historyCard.includes('问助手深度分析'), false);

  const composer = readFileSync(
    new URL('../lib/components/assistant/AssistantComposer.svelte', import.meta.url),
    'utf8',
  );
  assert.equal(composer.includes('assistant-reply-length'), false);
  assert.equal(composer.includes('reply-length-'), false);

  const settings = readFileSync(
    new URL('../lib/components/settings/AssistantSection.svelte', import.meta.url),
    'utf8',
  );
  assert.ok(settings.includes('settings-reply-length'));
});
