// 在 apps/web 下执行：node --test src/tests/comment-menu-and-long-press.test.mjs
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

import {
  buildPostMenuSpec,
  formatMenuPreviewHeader,
} from '../lib/components/browse/content-menu-model.ts';
import {
  createLongPressController,
  isInteractiveTarget,
  LONG_PRESS_DEFAULTS,
} from '../lib/utils/long-press.ts';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const webSrc = path.resolve(__dirname, '..');
const read = (rel) => fs.readFileSync(path.join(webSrc, rel), 'utf8');

function createFakeClock() {
  let nowMs = 1_000;
  let nextId = 1;
  const timers = new Map();
  return {
    now: () => nowMs,
    setTimer(fn, ms) {
      const id = nextId++;
      timers.set(id, { fn, at: nowMs + ms });
      return id;
    },
    clearTimer(id) {
      timers.delete(id);
    },
    advance(ms) {
      nowMs += ms;
      for (const [id, entry] of timers.entries()) {
        if (entry.at <= nowMs) {
          timers.delete(id);
          entry.fn();
        }
      }
    },
    pendingCount: () => timers.size,
  };
}

test('longPress 在达到延迟阈值后触发、震动并仅吞掉随后的单次合成 click', () => {
  const clock = createFakeClock();
  const triggers = [];
  const vibrated = [];
  const controller = createLongPressController(
    { onTrigger: (pt) => triggers.push(pt) },
    {
      setTimer: clock.setTimer,
      clearTimer: clock.clearTimer,
      now: clock.now,
      vibrate: (ms) => vibrated.push(ms),
      isInteractive: () => false,
      hasSelection: () => false,
    },
  );

  assert.equal(controller.start({ x: 120, y: 240 }, null, { touchCount: 1 }), true);
  clock.advance(LONG_PRESS_DEFAULTS.delayMs - 1);
  assert.equal(triggers.length, 0);

  clock.advance(1);
  assert.deepEqual(triggers, [{ x: 120, y: 240 }]);
  assert.deepEqual(vibrated, [12]);
  assert.equal(controller.shouldSuppressClick(), true);
  // 第二次 click 不得再被吞掉
  assert.equal(controller.shouldSuppressClick(), false);
});

test('longPress 在手指滑动超过 10px 时立即取消，不误触发滚动中的回复', () => {
  const clock = createFakeClock();
  let triggered = 0;
  const controller = createLongPressController(
    { onTrigger: () => (triggered += 1) },
    {
      setTimer: clock.setTimer,
      clearTimer: clock.clearTimer,
      now: clock.now,
      vibrate: () => {},
      isInteractive: () => false,
      hasSelection: () => false,
    },
  );

  assert.equal(controller.start({ x: 50, y: 100 }, null, { touchCount: 1 }), true);
  // 轻微抖动 <= 10px 不取消
  assert.equal(controller.move({ x: 56, y: 108 }), false);
  // 纵向滑动 > 10px 立即取消
  assert.equal(controller.move({ x: 56, y: 112 }), true);
  clock.advance(600);
  assert.equal(triggered, 0);
  assert.equal(clock.pendingCount(), 0);
});

test('longPress 在早松手、多指触控、非 touch 指针、文字选区及交互子元素上取消或忽略', () => {
  const clock = createFakeClock();
  let triggered = 0;
  let selectionActive = false;
  const controller = createLongPressController(
    { onTrigger: () => (triggered += 1), ignoreClosest: '[data-cid]' },
    {
      setTimer: clock.setTimer,
      clearTimer: clock.clearTimer,
      now: clock.now,
      vibrate: () => {},
      hasSelection: () => selectionActive,
    },
  );

  // 早松手
  assert.equal(controller.start({ x: 10, y: 10 }, null, { touchCount: 1 }), true);
  clock.advance(200);
  controller.cancel();
  clock.advance(500);
  assert.equal(triggered, 0);

  // 多指触控（即使已开始也会取消）
  assert.equal(controller.start({ x: 10, y: 10 }, null, { touchCount: 1 }), true);
  assert.equal(controller.start({ x: 10, y: 10 }, null, { touchCount: 2 }), false);
  clock.advance(500);
  assert.equal(triggered, 0);

  // 鼠标指针忽略
  assert.equal(controller.start({ x: 10, y: 10 }, null, { pointerType: 'mouse' }), false);

  // 有选区时忽略
  selectionActive = true;
  assert.equal(controller.start({ x: 10, y: 10 }, null, { touchCount: 1 }), false);
  selectionActive = false;

  // 交互目标与 ignoreClosest 检查
  const buttonTarget = { closest: (sel) => (sel.includes('button') ? {} : null) };
  const nestedCommentTarget = { closest: (sel) => (sel === '[data-cid]' ? {} : null) };
  assert.equal(isInteractiveTarget(buttonTarget), true);
  assert.equal(isInteractiveTarget(nestedCommentTarget, '[data-cid]'), true);
  assert.equal(isInteractiveTarget(nestedCommentTarget), false);
  assert.equal(controller.start({ x: 10, y: 10 }, buttonTarget, { touchCount: 1 }), false);
  assert.equal(controller.start({ x: 10, y: 10 }, nestedCommentTarget, { touchCount: 1 }), false);
  clock.advance(500);
  assert.equal(triggered, 0);
});

test('longPress 点击抑制窗口过期后不会吞掉后续正常点击', () => {
  const clock = createFakeClock();
  const controller = createLongPressController(
    { onTrigger: () => {} },
    {
      setTimer: clock.setTimer,
      clearTimer: clock.clearTimer,
      now: clock.now,
      vibrate: () => {},
      isInteractive: () => false,
      hasSelection: () => false,
    },
  );

  controller.start({ x: 1, y: 1 }, null, { touchCount: 1 });
  clock.advance(LONG_PRESS_DEFAULTS.delayMs);
  clock.advance(LONG_PRESS_DEFAULTS.clickSuppressMs + 1);
  assert.equal(controller.shouldSuppressClick(), false);
});

test('buildPostMenuSpec 为吧务楼中楼保留管理与删除回复并剔除冗余项', () => {
  const modComment = buildPostMenuSpec({
    isComment: true,
    hasReply: true,
    isSelf: false,
    canManage: true,
  });
  assert.deepEqual(
    modComment.map((item) => item.label),
    ['回复', '复制内容', '让 AI 分析', '屏蔽此人', '管理', '删除回复'],
  );
  assert.equal(modComment.find((i) => i.id === 'manage')?.separated, true);
  assert.equal(modComment.find((i) => i.id === 'delete')?.danger, true);

  const modFloor = buildPostMenuSpec({
    isComment: false,
    hasReply: true,
    isSelf: false,
    canManage: true,
  });
  assert.equal(modFloor.find((i) => i.id === 'delete')?.label, '删除这一楼');

  const selfComment = buildPostMenuSpec({
    isComment: true,
    hasReply: true,
    isSelf: true,
    canManage: true,
  });
  assert.equal(selfComment.some((i) => i.id === 'mute_user'), false);
  assert.equal(selfComment.some((i) => i.id === 'manage'), false);
  assert.equal(selfComment.find((i) => i.id === 'delete')?.separated, true);

  const regularComment = buildPostMenuSpec({
    isComment: true,
    hasReply: false,
    isSelf: false,
    canManage: false,
  });
  assert.deepEqual(
    regularComment.map((item) => item.label),
    ['复制内容', '让 AI 分析', '屏蔽此人'],
  );
});

test('formatMenuPreviewHeader 生成贴吧风格的简洁单行预览标题', () => {
  assert.equal(
    formatMenuPreviewHeader('烤～面～筋～', '  符合历史\n\n细节不错  '),
    '烤～面～筋～：符合历史 细节不错',
  );
  const long = formatMenuPreviewHeader('作者', 'a'.repeat(50), 10);
  assert.equal(long, '作者：aaaaaaaaaa…');
  assert.equal(formatMenuPreviewHeader('', '只有正文'), '只有正文');
});

test('楼中楼与楼层源码回归：三点菜单、cid 删除、长按绑定与冗余项清理到位', () => {
  const contentMenu = read('lib/components/browse/content-menu.ts');
  const floorSheet = read('lib/components/browse/FloorCommentsSheet.svelte');
  const postCard = read('lib/components/browse/PostCard.svelte');
  const menuSvelte = read('lib/components/ui/Menu.svelte');
  const threadView = read('lib/views/ThreadView.svelte');

  // 冗余入口不得再出现在内容菜单里
  for (const redundant of ['查看作者资料', '问助手分析此人', '按关键词本地屏蔽', '隐藏相似内容…']) {
    assert.ok(!contentMenu.includes(redundant), `content-menu.ts 不得再包含冗余项: ${redundant}`);
  }
  // 楼中楼删除必须以 comment.cid 作为 pid 传给 DeleteDialog
  assert.match(contentMenu, /const pid = isComment \? item\.cid : item\.pid;/);
  assert.match(contentMenu, /pid,/);

  // FloorCommentsSheet 必须提供每条楼中楼的三点按钮、长按与删后回调
  assert.match(floorSheet, /data-testid="comment-more-btn"/);
  assert.match(floorSheet, /aria-label="更多操作"/);
  assert.match(floorSheet, /data-testid="sheet-floor-more-btn"/);
  assert.match(floorSheet, /attachLongPress\(/);
  assert.match(floorSheet, /swrCache\.invalidateComments\(tid, currentPost\.pid\)/);
  assert.match(floorSheet, /onDeletedComment\?\.\(cid\)/);

  // PostCard 内嵌楼中楼与主楼均接入长按，主楼忽略 [data-cid]
  assert.match(postCard, /ignoreClosest:\s*'\[data-cid\]'/);
  assert.match(postCard, /attachLongPress\(/);
  assert.match(postCard, /onDeletedComment\?\.\(post\.pid, comment\.cid\)/);

  // Menu.svelte 支持手机端底部操作面板、单行预览 header 与取消按钮
  assert.match(menuSvelte, /data-testid="menu-bottom-sheet"/);
  assert.match(menuSvelte, /data-testid="menu-sheet-header"/);
  assert.match(menuSvelte, /data-testid="menu-sheet-cancel"/);
  assert.match(menuSvelte, /export function openMenuAt/);

  // ThreadView 正确传递 thread 与删除同步回调
  assert.match(threadView, /<FloorCommentsSheet[\s\S]*?\{thread\}/);
  assert.match(threadView, /<FloorCommentsSheet[\s\S]*?onDeletedComment=/);
  assert.match(threadView, /<FloorCommentsSheet[\s\S]*?onDeletedFloor=/);
});
