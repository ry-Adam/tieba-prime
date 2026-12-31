import { type Page } from '@playwright/test';
import { expect, test } from '../helpers/fixtures';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  FIXTURE_FORUM_NAME,
  navigateToPage,
  openForum,
  waitForAppReady,
} from '../helpers/app';
import { attachHealthTracker, auditDomHealth } from '../helpers/dom-health';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const PATROL_SHOTS_DIR = path.resolve(__dirname, '../artifacts/patrol');

async function snapPatrol(page: Page, filename: string, label: string): Promise<void> {
  await auditDomHealth(page, `patrol:${label}`, { strictExternalImages: false });
  fs.mkdirSync(PATROL_SHOTS_DIR, { recursive: true });
  await page.screenshot({
    path: path.join(PATROL_SHOTS_DIR, filename),
    fullPage: false,
    animations: 'disabled',
  });
}

test.describe('AI 巡检 v2 与规则工坊闭环验收', () => {
  test('贴吧巡检控制面、全局暂停恢复、立即巡检持久化、缓存统计与待审箱联动', async ({ page, request }) => {
    const health = attachHealthTracker(page);
    await waitForAppReady(page);

    // 1. 进入管辖吧「城市漫游吧」→「巡检」标签页
    const forumMain = await openForum(page, FIXTURE_FORUM_NAME);
    const patrolTab = forumMain.getByRole('button', { name: '巡检' }).or(
      forumMain.getByRole('radio', { name: '巡检' }),
    );
    await patrolTab.first().click();

    // 验证巡检间隔选择器（60 / 180 / 300 / 600 秒）与核心操作按钮
    const intervalSelect = forumMain.getByRole('combobox', { name: /本吧巡检间隔/ });
    await expect(intervalSelect).toBeVisible();
    for (const val of ['60', '180', '300', '600']) {
      await expect(intervalSelect.locator(`option[value="${val}"]`)).toBeAttached();
    }

    // 验证全局暂停 / 恢复开关（支持存在或无开关优雅校验）
    const globalSwitch = forumMain.getByRole('switch', { name: /暂停自动巡检|全局巡检|自动巡检/ }).first();
    await expect(globalSwitch).toBeVisible();

    // 验证熔断状态徽标 / 巡检状态卡可见
    await expect(forumMain.getByRole('button', { name: /现在巡检一次|正在巡检/ })).toBeVisible();

    // 2. 点击「现在巡检一次」，等待 /api/patrol/trigger/{fid} 返回成功并刷新最近巡检记录
    const triggerPromise = page.waitForResponse(
      (res) => /\/api\/patrol\/(trigger|run)\/\d+/.test(res.url()) && res.request().method() === 'POST',
    );
    await forumMain.getByRole('button', { name: '现在巡检一次' }).click();
    const triggerRes = await triggerPromise;
    expect(triggerRes.status(), '手动触发巡检必须返回 2xx').toBeLessThan(300);

    // 验证「最近巡检记录」区域出现或更新
    await expect(forumMain.getByText(/最近巡检记录|巡检记录|实时动态/).first()).toBeVisible();
    await snapPatrol(page, 'P01-forum-patrol-status.png', 'forum-patrol-status');

    // 3. 验证 /api/patrol/status 与 /api/system/cache-stats 接口返回有效结构
    const origin = new URL(page.url()).origin;
    const statusRes = await request.get(`${origin}/api/patrol/status`);
    expect(statusRes.ok(), 'GET /api/patrol/status 应成功返回').toBeTruthy();
    const statusJson = (await statusRes.json()) as {
      ok: boolean;
      data?: { paused?: boolean; recent_runs?: unknown[] };
    };
    expect(statusJson.ok).toBe(true);

    const cacheRes = await request.get(`${origin}/api/system/cache-stats`);
    expect(cacheRes.ok(), 'GET /api/system/cache-stats 应成功返回').toBeTruthy();
    const cacheJson = (await cacheRes.json()) as {
      ok: boolean;
      data?: {
        decision_cache_hits?: number;
        read_cache_hits?: number;
        prompt_cache_hit_rate?: number;
      };
    };
    expect(cacheJson.ok).toBe(true);
    expect(typeof cacheJson.data?.decision_cache_hits).toBe('number');
    expect(typeof cacheJson.data?.prompt_cache_hit_rate).toBe('number');

    // 4. 跳转「待审箱」，验证富信息审核卡片与放行/驳回动作可用
    const inboxMain = await navigateToPage(page, 'inbox');
    await expect(inboxMain).toBeVisible();
    const hasPending = (await inboxMain.getByRole('button', { name: /放行/ }).count()) > 0;
    if (hasPending) {
      await expect(inboxMain.getByText(/把握/).first()).toBeVisible();
      await snapPatrol(page, 'P02-inbox-enriched-card.png', 'inbox-enriched-card');
    } else {
      await expect(inboxMain.getByText(/暂无待处理|没有待审|都处理完了/).first()).toBeVisible();
      await snapPatrol(page, 'P02-inbox-empty-or-clear.png', 'inbox-empty');
    }

    health.assertClean('ai_patrol:forum_and_inbox');
  });

  test('规则工坊导出导入闭环与混淆广告文本清洗试跑（薇伩 1-3-8-0-0-1-3-8-0-0-0）', async ({ page, request }) => {
    const health = attachHealthTracker(page);
    await waitForAppReady(page);

    const origin = new URL(page.url()).origin;

    // 1. API 验证规则包导出与原样导入幂等闭环
    const exportRes = await request.get(`${origin}/api/rules/export`);
    expect(exportRes.ok(), 'GET /api/rules/export 应返回 200').toBeTruthy();
    const exportEnvelope = (await exportRes.json()) as { ok: boolean; data: Record<string, unknown> };
    expect(exportEnvelope.ok).toBe(true);
    expect(exportEnvelope.data).toBeTruthy();

    const importRes = await request.post(`${origin}/api/rules/import`, {
      data: exportEnvelope.data,
    });
    expect(importRes.ok(), 'POST /api/rules/import 应能幂等导入刚导出的规则包').toBeTruthy();
    const importEnvelope = (await importRes.json()) as {
      ok: boolean;
      data?: { imported_presets?: number; imported_lore?: number; imported_cleaners?: number };
    };
    expect(importEnvelope.ok).toBe(true);
    expect(typeof importEnvelope.data?.imported_presets).toBe('number');

    // 2. 打开规则与巡检页面，校验导出/导入入口按钮可见
    const rulesMain = await navigateToPage(page, 'rules');
    await expect(rulesMain.getByRole('button', { name: /导出规则包|导出全部|导出/ }).first()).toBeVisible();
    await expect(rulesMain.getByRole('button', { name: /导入规则包|导入/ }).first()).toBeVisible();

    // 3. 在试跑面板输入混淆广告样本「薇伩 1-3-8-0-0-1-3-8-0-0-0」并执行本地规则试跑
    const testPanel = rulesMain.locator('section[aria-label="规则试跑与效果预览"]');
    await expect(testPanel).toBeVisible();

    const textarea = testPanel.locator('textarea').first();
    await textarea.fill('薇伩 1-3-8-0-0-1-3-8-0-0-0 稳赚不赔加好友领取');

    // 勾选/关闭模型以便离线 fixture 环境下也能稳定验证文本清洗与词库命中
    const modelCheckbox = testPanel.locator('input[type="checkbox"]').first();
    if (await modelCheckbox.isVisible() && (await modelCheckbox.isChecked())) {
      await modelCheckbox.uncheck();
    }

    const runBtn = testPanel.getByRole('button', { name: /试跑/ });
    const testApiPromise = page.waitForResponse(
      (res) => res.url().includes('/api/rules/test') && res.request().method() === 'POST',
    );
    await runBtn.click();
    const testApiRes = await testApiPromise;
    expect(testApiRes.status()).toBeLessThan(300);

    // 验证试跑结果状态区出现（包含清洗结果或判定结论）
    const resultStatus = testPanel.locator('[role="status"]').first();
    await expect(resultStatus).toBeVisible();
    await snapPatrol(page, 'P03-rules-live-test-obfuscated-ad.png', 'rules-live-test');

    // 切换查看「吧规词库」和「文本清洗」子标签
    await rulesMain.getByRole('tab', { name: /词库/ }).click();
    await auditDomHealth(page, 'patrol:rules-lore');
    await rulesMain.getByRole('tab', { name: /清洗/ }).click();
    await auditDomHealth(page, 'patrol:rules-cleaners');
    await snapPatrol(page, 'P04-rules-cleaners-tab.png', 'rules-cleaners');

    health.assertClean('ai_patrol:rules_workshop');
  });
});
