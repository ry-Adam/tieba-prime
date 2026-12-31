// 在仓库根目录执行：node --test apps/web/src/lib/components/ui/ban-reason.test.mjs
import assert from 'node:assert/strict';
import test from 'node:test';

import {
  applyBanReasonChoice,
  BAN_REASON_CUSTOM,
  isNativeBanReason,
  NATIVE_BAN_REASONS,
  resolveBanReasonChoice,
} from './ban-reason.ts';

const EXPECTED_REASONS = [
  '辱骂吧务，对吧务工作造成干扰，给予封禁处罚。',
  '恶意刷屏、挖坟、水贴、抢楼，给予封禁处罚。',
  '大量散布广告，发表交易帖，屡教不改，给予封禁处罚。',
  '人身攻击、地域歧视、言论不雅，给予封禁处罚。',
  '发表政治贴、色情贴，此处不宜，给予封禁处罚。',
];

test('NATIVE_BAN_REASONS 包含全部 5 条官方原生封禁理由且标点完全一致', () => {
  assert.equal(NATIVE_BAN_REASONS.length, 5);
  assert.deepEqual([...NATIVE_BAN_REASONS], EXPECTED_REASONS);
  for (const reason of EXPECTED_REASONS) {
    assert.equal(isNativeBanReason(reason), true);
  }
  assert.equal(isNativeBanReason(''), false);
  assert.equal(isNativeBanReason('自定义理由'), false);
});

test('空字符串默认为不填理由（非自定义）', () => {
  assert.equal(resolveBanReasonChoice(''), '');
  assert.deepEqual(applyBanReasonChoice('', '旧自定义内容'), {
    value: '',
    isCustom: false,
  });
});

test('选择每条原生理由都会直接返回原文且不展开自定义输入框', () => {
  for (const reason of NATIVE_BAN_REASONS) {
    assert.equal(resolveBanReasonChoice(reason), reason);
    assert.deepEqual(applyBanReasonChoice(reason, '保留草稿'), {
      value: reason,
      isCustom: false,
    });
  }
});

test('切换到自定义理由会展开自定义输入框并保留既有自定义文本', () => {
  assert.deepEqual(applyBanReasonChoice(BAN_REASON_CUSTOM, ''), {
    value: '',
    isCustom: true,
  });
  assert.deepEqual(applyBanReasonChoice(BAN_REASON_CUSTOM, '多次引战'), {
    value: '多次引战',
    isCustom: true,
  });
});

test('从既有自定义理由回显（如编辑循封规则）自动选中自定义项并保留原文', () => {
  const existing = '长期恶意盗图冒充他人';
  assert.equal(resolveBanReasonChoice(existing), BAN_REASON_CUSTOM);
  assert.deepEqual(applyBanReasonChoice(resolveBanReasonChoice(existing), existing), {
    value: existing,
    isCustom: true,
  });
});

test('从自定义理由切回原生理由或空值会干净更新值', () => {
  const custom = '临时测试理由';
  const toNative = applyBanReasonChoice(NATIVE_BAN_REASONS[2], custom);
  assert.deepEqual(toNative, {
    value: NATIVE_BAN_REASONS[2],
    isCustom: false,
  });
  assert.equal(resolveBanReasonChoice(toNative.value), NATIVE_BAN_REASONS[2]);

  const toBlank = applyBanReasonChoice('', custom);
  assert.deepEqual(toBlank, {
    value: '',
    isCustom: false,
  });
  assert.equal(resolveBanReasonChoice(toBlank.value), '');
});
