// 在 apps/web 下执行：node --test src/tests/assistant-batch-confirm.test.mjs
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

import {
  buildConfirmActionBody,
  computeExcludedTargets,
  formatConfirmButtonLabel,
  invertExcludedTargets,
  parseBatchTargets,
  toggleExcludedTarget,
} from '../lib/components/assistant/confirmTargets.ts';
import {
  TOOL_LABELS_ZH,
  humanToolLabel,
  humanizeErrorText,
} from '../lib/components/assistant/toolLabels.ts';

const root = fileURLToPath(new URL('../..', import.meta.url));
const readSrc = (rel) => readFileSync(join(root, 'src', rel), 'utf8');

test('批量采集与循环封禁中文工具标签及报错脱敏', () => {
  assert.equal(TOOL_LABELS_ZH.harvest_forum_candidates, '批量采集贴吧活跃用户与发言样本');
  assert.equal(TOOL_LABELS_ZH.create_batch_loop_ban, '批量封禁并加入循环封禁');

  assert.equal(
    humanToolLabel('harvest_forum_candidates', ''),
    '批量采集贴吧活跃用户与发言样本',
  );
  assert.equal(
    humanToolLabel('harvest_forum_candidates', 'harvest_forum_candidates'),
    '批量采集贴吧活跃用户与发言样本',
  );
  assert.equal(
    humanToolLabel('create_batch_loop_ban', 'create_batch_loop_ban'),
    '批量封禁并加入循环封禁',
  );

  const humanized = humanizeErrorText(
    '工具「harvest_forum_candidates」失败，未能触发 create_batch_loop_ban',
  );
  assert.ok(!humanized.includes('harvest_forum_candidates'));
  assert.ok(!humanized.includes('create_batch_loop_ban'));
  assert.ok(humanized.includes('批量采集贴吧活跃用户与发言样本'));
  assert.ok(humanized.includes('批量封禁并加入循环封禁'));
});

test('parseBatchTargets 兼容对象与纯字符串混合名单，并按 target 去重保序', () => {
  const parsed = parseBatchTargets({
    fid: 1001,
    day: 10,
    also_block_now: true,
    targets: [
      {
        target: 'tb.1.aaa',
        nick_name: '广告小号A',
        evidence: '连续在 3 个帖子下发布引流二维码',
      },
      {
        target: '纯昵称对象',
        nick_name: '纯昵称对象',
        evidence: '刷屏辱骂',
      },
      'tb.1.ccc',
      {
        target: 'tb.1.aaa',
        nick_name: '重复条目不应覆盖主序',
      },
      {
        target: 'tb.1.ccc',
        nick_name: '补全昵称C',
        evidence: '补全证据C',
      },
      '',
      null,
    ],
  });

  assert.deepEqual(parsed, [
    {
      target: 'tb.1.aaa',
      displayName: '广告小号A',
      secondaryTarget: 'tb.1.aaa',
      evidence: '连续在 3 个帖子下发布引流二维码',
    },
    {
      target: '纯昵称对象',
      displayName: '纯昵称对象',
      secondaryTarget: null,
      evidence: '刷屏辱骂',
    },
    {
      target: 'tb.1.ccc',
      displayName: '补全昵称C',
      secondaryTarget: 'tb.1.ccc',
      evidence: '补全证据C',
    },
  ]);

  // 单目标普通确认卡（无 targets 数组）应返回空数组，不改变原有展示
  assert.deepEqual(parseBatchTargets({ fid: 1001, target: 'tb.1.single', day: 3 }), []);
  assert.deepEqual(parseBatchTargets({ fid: 1001, targets: [] }), []);
  assert.deepEqual(parseBatchTargets(null), []);
});

test('批量勾选剔除、反选、剔除名单计算与主按钮文案', () => {
  const items = parseBatchTargets({
    targets: [
      { target: 'u1', nick_name: '用户一' },
      { target: 'u2', nick_name: '用户二' },
      { target: 'u3', nick_name: '用户三' },
    ],
  });

  // 默认全选
  let excluded = [];
  assert.deepEqual(computeExcludedTargets(items, excluded), []);
  assert.equal(
    formatConfirmButtonLabel({ answering: false, totalTargets: items.length, selectedCount: 3 }),
    '确认执行',
  );

  // 取消勾选 u2
  excluded = toggleExcludedTarget(excluded, 'u2');
  assert.deepEqual(computeExcludedTargets(items, excluded), ['u2']);
  assert.equal(
    formatConfirmButtonLabel({ answering: false, totalTargets: items.length, selectedCount: 2 }),
    '确认执行（2 人）',
  );

  // 反选：变成只保留 u2，剔除 u1 与 u3
  excluded = invertExcludedTargets(items, excluded);
  assert.deepEqual(computeExcludedTargets(items, excluded), ['u1', 'u3']);
  assert.equal(
    formatConfirmButtonLabel({ answering: false, totalTargets: items.length, selectedCount: 1 }),
    '确认执行（1 人）',
  );

  // 全部取消勾选
  excluded = toggleExcludedTarget(excluded, 'u2');
  assert.deepEqual(computeExcludedTargets(items, excluded), ['u1', 'u2', 'u3']);
  assert.equal(
    formatConfirmButtonLabel({ answering: false, totalTargets: items.length, selectedCount: 0 }),
    '确认执行（0 人）',
  );

  // 执行中状态与非批量确认卡
  assert.equal(
    formatConfirmButtonLabel({ answering: true, totalTargets: items.length, selectedCount: 2 }),
    '正在执行…',
  );
  assert.equal(
    formatConfirmButtonLabel({ answering: false, totalTargets: 0, selectedCount: 0 }),
    '确认执行',
  );
});

test('buildConfirmActionBody 仅在确认执行且存在剔除对象时附带 excluded_targets', () => {
  const approvedAll = buildConfirmActionBody(true);
  assert.deepEqual(approvedAll, { approve: true, approved: true });
  assert.equal('excluded_targets' in approvedAll, false);

  const approvedEmpty = buildConfirmActionBody(true, []);
  assert.deepEqual(approvedEmpty, { approve: true, approved: true });
  assert.equal('excluded_targets' in approvedEmpty, false);

  const cancelledWithExcluded = buildConfirmActionBody(false, ['u1', 'u2']);
  assert.deepEqual(cancelledWithExcluded, { approve: false, approved: false });
  assert.equal('excluded_targets' in cancelledWithExcluded, false);

  const approvedWithExcluded = buildConfirmActionBody(true, [' u2 ', 'u1', 'u2', '']);
  assert.deepEqual(approvedWithExcluded, {
    approve: true,
    approved: true,
    excluded_targets: ['u2', 'u1'],
  });
});

test('ConfirmCard / api / assistant store 静态接入校验', () => {
  const confirmCardSrc = readSrc('lib/components/assistant/ConfirmCard.svelte');
  assert.match(confirmCardSrc, /also_block_now:\s*'立即执行首轮封禁'/);
  assert.match(confirmCardSrc, /evidence:\s*'判定依据'/);
  assert.match(confirmCardSrc, /scanned_threads:\s*'扫描帖数'/);
  assert.match(confirmCardSrc, /处置名单（已选 \{selectedCount\} \/ 共 \{batchTargets\.length\} 人）/);
  assert.match(confirmCardSrc, /max-h-60[\s\S]*overflow-y-auto/);
  assert.match(confirmCardSrc, />全选<\/button>/);
  assert.match(confirmCardSrc, />反选<\/button>/);
  assert.match(confirmCardSrc, /selectedCount === 0/);
  assert.ok(!confirmCardSrc.includes('{@html'));
  assert.ok(!/\bwindow\.(alert|confirm|prompt)\b/.test(confirmCardSrc));

  const apiSrc = [
    readSrc('lib/api.ts'),
    readSrc('lib/api/assistant.ts'),
  ].join('\n');
  assert.match(apiSrc, /answerCard:\s*async\s*\(\s*token:\s*string,\s*approve:\s*boolean,\s*excludedTargets\?:\s*string\[\]/);
  assert.match(apiSrc, /buildConfirmActionBody\(approve,\s*excludedTargets\)/);

  const storeSrc = readSrc('lib/stores/assistant.svelte.ts');
  assert.match(storeSrc, /async answer\(token:\s*string,\s*approve:\s*boolean,\s*excludedTargets\?:\s*string\[\]\)/);
});
