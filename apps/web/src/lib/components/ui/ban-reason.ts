export const NATIVE_BAN_REASONS = [
  '辱骂吧务，对吧务工作造成干扰，给予封禁处罚。',
  '恶意刷屏、挖坟、水贴、抢楼，给予封禁处罚。',
  '大量散布广告，发表交易帖，屡教不改，给予封禁处罚。',
  '人身攻击、地域歧视、言论不雅，给予封禁处罚。',
  '发表政治贴、色情贴，此处不宜，给予封禁处罚。',
] as const;

export type NativeBanReason = (typeof NATIVE_BAN_REASONS)[number];

export const BAN_REASON_CUSTOM = '__custom__' as const;

export type BanReasonChoice = '' | NativeBanReason | typeof BAN_REASON_CUSTOM;

export function isNativeBanReason(value: string): value is NativeBanReason {
  return (NATIVE_BAN_REASONS as readonly string[]).includes(value);
}

/** 根据当前封禁理由字符串推导下拉框应选中的项 */
export function resolveBanReasonChoice(value: string): BanReasonChoice {
  if (!value) return '';
  if (isNativeBanReason(value)) return value;
  return BAN_REASON_CUSTOM;
}

/** 根据下拉框新选项与当前自定义草稿，返回新的理由值与是否展示自定义输入框 */
export function applyBanReasonChoice(
  choice: string,
  currentCustom: string,
): { value: string; isCustom: boolean } {
  if (choice === BAN_REASON_CUSTOM) {
    return { value: currentCustom, isCustom: true };
  }
  if (!choice) {
    return { value: '', isCustom: false };
  }
  return { value: choice, isCustom: false };
}
