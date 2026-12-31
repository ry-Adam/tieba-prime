import { expect, test as base } from '@playwright/test';
import { acceptDisclaimer } from './app';

/**
 * 全套用例统一的 `test`：默认视为已同意首次启动的「使用须知」，避免弹窗阻断业务用例。
 * 需要验证首次启动弹窗时，请用 `browser.newContext()` 自建干净上下文（不经过本 fixture）。
 */
export const test = base.extend({
  context: async ({ context }, use) => {
    await acceptDisclaimer(context);
    await use(context);
  },
});

export { expect };
