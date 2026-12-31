import type { Page } from '@playwright/test';
import { expect, test } from '../helpers/fixtures';
import {
  SELECTORS,
  navigateToPage,
  startFreshServer,
  waitForAppReady,
  type FreshServerHandle,
} from '../helpers/app';
import { attachHealthTracker } from '../helpers/dom-health';
import {
  getLastUserText,
  getToolResults,
  startMockLlmServer,
  type MockLlmServer,
} from '../helpers/mock-llm';

interface ApiEnvelope<T> {
  ok: boolean;
  data: T;
  error?: string;
}

async function apiGet<T>(baseUrl: string, apiPath: string): Promise<T> {
  const res = await fetch(`${baseUrl}${apiPath}`);
  expect(res.ok, `GET ${apiPath} failed with ${res.status}`).toBeTruthy();
  const body = (await res.json()) as ApiEnvelope<T>;
  return body.data;
}

async function apiPut<T>(baseUrl: string, apiPath: string, payload: unknown): Promise<T> {
  const res = await fetch(`${baseUrl}${apiPath}`, {
    method: 'PUT',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify(payload),
  });
  expect(res.ok, `PUT ${apiPath} failed with ${res.status}`).toBeTruthy();
  const body = (await res.json()) as ApiEnvelope<T>;
  return body.data;
}

interface BawuLogSnapshot {
  postLogs: Array<{ id?: string; operator?: string; target?: string; action?: string; detail?: string }>;
  userLogs: Array<{ id?: string; operator?: string; target?: string; action?: string; detail?: string }>;
  blocks: Array<{ user_id: number; user_name: string; nick_name: string; portrait: string; day: number }>;
  loopBans: Array<{ id: string; fid: number; portrait: string; nick_name: string; status: string }>;
}

async function snapshotForumWrites(baseUrl: string, fid = 1001): Promise<BawuLogSnapshot> {
  const [postLogs, userLogs, blocks, loopBans] = await Promise.all([
    apiGet<BawuLogSnapshot['postLogs']>(baseUrl, `/api/forums/${fid}/bawu-logs?kind=post`),
    apiGet<BawuLogSnapshot['userLogs']>(baseUrl, `/api/forums/${fid}/bawu-logs?kind=user`),
    apiGet<BawuLogSnapshot['blocks']>(baseUrl, `/api/forums/${fid}/blocks`),
    apiGet<BawuLogSnapshot['loopBans']>(baseUrl, '/api/loop-bans'),
  ]);
  return { postLogs, userLogs, blocks, loopBans };
}

async function reloadAndWait(page: Page, baseUrl: string) {
  await page.goto(baseUrl, { waitUntil: 'domcontentloaded' });
  await expect(page.locator(SELECTORS.activeMain).first()).toBeVisible({ timeout: 12_000 });
}

async function openAiSettings(page: Page) {
  const main = await navigateToPage(page, 'settings');
  await expect(main).toBeVisible();
  await main
    .getByRole('navigation', { name: '设置分类' })
    .getByRole('button', { name: 'AI 助手与模型' })
    .click();
  await expect(main.getByRole('heading', { name: '模型服务' }).or(main.getByText('模型服务')).first()).toBeVisible();
  return main;
}

async function openAssistantDrawer(page: Page) {
  const input = page.getByRole('textbox', { name: '问助手' });
  if (!(await input.isVisible().catch(() => false))) {
    const btn = page
      .locator('header')
      .getByRole('button', { name: /AI 助手|打开助手|助手/ })
      .first();
    await expect(btn).toBeVisible();
    await btn.click();
  }
  await expect(input).toBeVisible({ timeout: 8_000 });
  return page.locator('aside').filter({ has: input }).first();
}

async function sendAssistantPrompt(page: Page, promptText: string) {
  const drawer = await openAssistantDrawer(page);
  const input = drawer.getByRole('textbox', { name: '问助手' });
  await expect(input).toBeVisible();
  await input.fill(promptText);
  await drawer.getByRole('button', { name: '发送' }).click();
  return drawer;
}

test.describe('AI Assistant E2E (local mock-llm + fixture Baidu)', () => {
  test.describe.configure({ mode: 'serial' });
  test.setTimeout(60_000);

  let srv: FreshServerHandle;
  let mockLlm: MockLlmServer;

  test.beforeAll(async () => {
    mockLlm = await startMockLlmServer({
      modelId: 'mock-assistant-1',
      apiKey: 'sk-mock-local-key',
    });
    srv = await startFreshServer();
  });

  test.afterAll(async () => {
    await mockLlm?.close();
    await srv?.stop();
  });

  test('1. Configure AI provider to local mock-llm via UI and verify backend persistence', async ({ page }) => {
    const health = attachHealthTracker(page);
    await waitForAppReady(page, srv.url);

    const main = await openAiSettings(page);
    await main.getByRole('button', { name: '添加模型' }).first().click();

    const modal = page.getByRole('dialog');
    await expect(modal).toBeVisible();

    await modal.getByRole('textbox', { name: '名称' }).fill('本地Mock模型');
    await modal.getByRole('textbox', { name: '接口地址' }).fill(mockLlm.baseUrl);
    await modal.locator('input[type="password"]').fill(mockLlm.apiKey);
    await modal.getByRole('textbox', { name: '模型' }).fill(mockLlm.modelId);

    // Ensure protocol is OpenAI compatible (default or explicit)
    await modal.getByRole('button', { name: '保存并测试' }).click();

    await expect(modal).toBeHidden({ timeout: 12_000 });
    await expect(main.getByRole('button', { name: /本地Mock模型/ }).first()).toBeVisible();

    const providers = await apiGet<Array<{ id: string; name: string; base_url: string; model_name: string; enabled: boolean }>>(
      srv.url,
      '/api/models/providers',
    );
    const created = providers.find((p) => p.name === '本地Mock模型');
    expect(created).toBeTruthy();
    expect(created?.base_url).toContain(`127.0.0.1:${mockLlm.port}`);
    expect(created?.model_name).toBe(mockLlm.modelId);
    expect(created?.enabled).toBe(true);

    // Reload and verify UI still displays the saved provider
    await reloadAndWait(page, srv.url);
    const reloadedMain = await openAiSettings(page);
    await expect(reloadedMain.getByRole('button', { name: /本地Mock模型/ }).first()).toBeVisible();

    mockLlm.assertNoSecretsLeaked();
    health.assertClean('ai-assistant:configure-provider');
  });

  test('2. AI permission switches persist to backend across reload', async ({ page }) => {
    const health = attachHealthTracker(page);
    await waitForAppReady(page, srv.url);

    const main = await openAiSettings(page);

    const readOnlySwitch = main.getByRole('switch', { name: '只读模式' });
    await expect(readOnlySwitch).toBeVisible();
    await expect(readOnlySwitch).toHaveAttribute('aria-checked', 'false');

    // Toggle 只读模式 ON and wait for backend PUT
    await Promise.all([
      page.waitForResponse((res) => res.url().includes('/api/assistant/config') && res.request().method() === 'PUT' && res.ok()),
      readOnlySwitch.click(),
    ]);
    await expect(readOnlySwitch).toHaveAttribute('aria-checked', 'true');

    let cfg = await apiGet<{ permissions: { read_only_lock: boolean; moderation_write: string } }>(
      srv.url,
      '/api/assistant/config',
    );
    expect(cfg.permissions.read_only_lock).toBe(true);

    // Reload and confirm read-only lock stays ON
    await reloadAndWait(page, srv.url);
    const reloadedMain = await openAiSettings(page);
    const readOnlyAfterReload = reloadedMain.getByRole('switch', { name: '只读模式' });
    await expect(readOnlyAfterReload).toHaveAttribute('aria-checked', 'true');

    // Turn 只读模式 OFF and set 吧务处置 -> 禁止, then reload and verify
    await Promise.all([
      page.waitForResponse((res) => res.url().includes('/api/assistant/config') && res.request().method() === 'PUT' && res.ok()),
      readOnlyAfterReload.click(),
    ]);
    await expect(readOnlyAfterReload).toHaveAttribute('aria-checked', 'false');

    const modPermGroup = reloadedMain.getByRole('radiogroup', { name: '吧务处置权限' });
    await expect(modPermGroup).toBeVisible();
    await Promise.all([
      page.waitForResponse((res) => res.url().includes('/api/assistant/config') && res.request().method() === 'PUT' && res.ok()),
      modPermGroup.getByRole('radio', { name: '禁止' }).click(),
    ]);

    cfg = await apiGet(srv.url, '/api/assistant/config');
    expect(cfg.permissions.read_only_lock).toBe(false);
    expect(cfg.permissions.moderation_write).toBe('disabled');

    await reloadAndWait(page, srv.url);
    const mainAgain = await openAiSettings(page);
    await expect(mainAgain.getByRole('switch', { name: '只读模式' })).toHaveAttribute('aria-checked', 'false');
    await expect(
      mainAgain.getByRole('radiogroup', { name: '吧务处置权限' }).getByRole('radio', { name: '禁止' }),
    ).toHaveAttribute('aria-checked', 'true');

    // Restore 吧务处置 -> 需确认 for upcoming interactive confirm-card tests
    await Promise.all([
      page.waitForResponse((res) => res.url().includes('/api/assistant/config') && res.request().method() === 'PUT' && res.ok()),
      mainAgain.getByRole('radiogroup', { name: '吧务处置权限' }).getByRole('radio', { name: '需确认' }).click(),
    ]);
    cfg = await apiGet(srv.url, '/api/assistant/config');
    expect(cfg.permissions.moderation_write).toBe('confirm');

    health.assertClean('ai-assistant:permissions-persist');
  });

  test('3. Read tool call + streaming SSE answer renders cleanly', async ({ page }) => {
    const health = attachHealthTracker(page);
    let sawToolResultWithFixture = false;
    mockLlm.clearRequests();
    mockLlm.setHandler((body) => {
      if ((body.tools?.length ?? 0) === 0) return null;
      const toolResults = getToolResults(body);
      if (toolResults.length === 0) {
        const lastUser = getLastUserText(body);
        if (lastUser.includes('查一下城市漫游吧')) {
          return {
            kind: 'tool_calls',
            calls: [
              {
                id: 'call_read_threads_1',
                name: 'get_forum_threads',
                arguments: { fid: 1001, page: 1 },
              },
            ],
          };
        }
        return null;
      }
      const joined = toolResults.map((m) => String(m.content ?? '')).join('\n');
      if (joined.includes('城市漫游吧') && joined.includes('3 条主题帖')) {
        sawToolResultWithFixture = true;
      }
      return {
        kind: 'text',
        chunks: [
          '已查询到城市漫游吧最新主题帖：',
          '包含《雨后的老街，试试这组三张夜景》和《兼职带路，日结，进群领资料》。',
        ],
        text: '已查询到城市漫游吧最新主题帖：包含《雨后的老街，试试这组三张夜景》和《兼职带路，日结，进群领资料》。',
      };
    });

    await waitForAppReady(page, srv.url);
    const drawer = await sendAssistantPrompt(page, '查一下城市漫游吧最近有什么帖子');

    await expect(
      drawer.getByText('已查询到城市漫游吧最新主题帖：包含《雨后的老街，试试这组三张夜景》和《兼职带路，日结，进群领资料》。'),
    ).toBeVisible({ timeout: 15_000 });
    expect(sawToolResultWithFixture).toBe(true);
    expect(mockLlm.chatRequests().length).toBeGreaterThanOrEqual(2);

    await drawer.getByRole('button', { name: '关闭' }).first().click();
    await expect(page.getByRole('textbox', { name: '问助手' })).toBeHidden();
    mockLlm.assertNoSecretsLeaked();
    health.assertClean('ai-assistant:read-tool-sse');
  });

  test('4. Moderation write tool creates confirm card, cancel keeps 0 Baidu writes', async ({ page }) => {
    const health = attachHealthTracker(page);
    const before = await snapshotForumWrites(srv.url, 1001);
    mockLlm.clearRequests();
    mockLlm.setHandler((body) => {
      if ((body.tools?.length ?? 0) === 0) return null;
      const toolResults = getToolResults(body);
      if (toolResults.length === 0 && getLastUserText(body).includes('删掉兼职广告帖')) {
        return {
          kind: 'tool_calls',
          calls: [
            {
              id: 'call_del_3002',
              name: 'delete_thread',
              arguments: { fid: 1001, tid: 3002, reason: '兼职引流广告' },
            },
          ],
        };
      }
      return { kind: 'text', text: '已生成删帖确认单，等待你的确认。' };
    });

    await waitForAppReady(page, srv.url);
    const drawer = await sendAssistantPrompt(page, '请帮我删掉兼职广告帖 3002');

    const card = drawer.locator('article[aria-label^="操作确认卡："]').last();
    await expect(card).toBeVisible({ timeout: 15_000 });
    await expect(card).toContainText('3002');
    await expect(card).toContainText('兼职引流广告');

    // Before clicking confirm/cancel, mock Baidu MUST have 0 new writes
    const mid = await snapshotForumWrites(srv.url, 1001);
    expect(mid.postLogs.length).toBe(before.postLogs.length);
    expect(mid.userLogs.length).toBe(before.userLogs.length);

    // Click cancel
    await card.getByRole('button', { name: '取消' }).click();
    await expect(card).toContainText('已取消', { timeout: 10_000 });

    const after = await snapshotForumWrites(srv.url, 1001);
    expect(after.postLogs.length).toBe(before.postLogs.length);
    expect(after.userLogs.length).toBe(before.userLogs.length);

    mockLlm.assertNoSecretsLeaked();
    health.assertClean('ai-assistant:confirm-card-cancel');
  });

  test('5. Multi-target confirm card supports excluding a target and writes ONLY non-excluded target', async ({ page }) => {
    const health = attachHealthTracker(page);
    const before = await snapshotForumWrites(srv.url, 1001);
    mockLlm.clearRequests();
    mockLlm.setHandler((body) => {
      if ((body.tools?.length ?? 0) === 0) return null;
      const toolResults = getToolResults(body);
      if (toolResults.length === 0 && getLastUserText(body).includes('批量封禁')) {
        return {
          kind: 'tool_calls',
          calls: [
            {
              id: 'call_batch_loop_1',
              name: 'create_batch_loop_ban',
              arguments: {
                fid: 1001,
                day: 1,
                also_block_now: true,
                reason: '批量测试封禁',
                targets: ['tb.1.leaf', 'tb.1.dusk'],
              },
            },
          ],
        };
      }
      return { kind: 'text', text: '已生成批量封禁确认卡，请勾选确认对象。' };
    });

    await waitForAppReady(page, srv.url);
    const drawer = await sendAssistantPrompt(page, '请批量封禁 tb.1.leaf 和 tb.1.dusk 1 天并循封');

    const card = drawer.locator('article[aria-label^="操作确认卡："]').last();
    await expect(card).toBeVisible({ timeout: 15_000 });

    // Confirm card should show checkboxes for both targets
    const checkboxes = card.locator('input[type="checkbox"]');
    await expect(checkboxes).toHaveCount(2);

    // Uncheck tb.1.dusk (exclude it)
    const duskCheckbox = card.locator('label', { hasText: 'tb.1.dusk' }).locator('input[type="checkbox"]');
    await expect(duskCheckbox).toBeVisible();
    await duskCheckbox.uncheck();
    await expect(duskCheckbox).not.toBeChecked();

    // Still 0 Baidu writes prior to confirmation
    const beforeConfirm = await snapshotForumWrites(srv.url, 1001);
    expect(beforeConfirm.blocks.length).toBe(before.blocks.length);
    expect(beforeConfirm.loopBans.length).toBe(before.loopBans.length);

    // Confirm execution (label reflects 1 selected target)
    const confirmBtn = card.locator('button.btn-primary');
    await expect(confirmBtn).toBeEnabled();
    await expect(confirmBtn).toContainText('1');
    await confirmBtn.click();

    await expect(card).toContainText('已执行', { timeout: 15_000 });

    const after = await snapshotForumWrites(srv.url, 1001);
    const newBlocks = after.blocks.filter(
      (b) => !before.blocks.some((old) => old.portrait === b.portrait),
    );
    const newLoops = after.loopBans.filter(
      (l) => !before.loopBans.some((old) => old.id === l.id),
    );

    expect(newBlocks.some((b) => b.portrait === 'tb.1.leaf')).toBe(true);
    expect(newBlocks.some((b) => b.portrait === 'tb.1.dusk')).toBe(false);
    expect(newLoops.some((l) => l.portrait === 'tb.1.leaf')).toBe(true);
    expect(newLoops.some((l) => l.portrait === 'tb.1.dusk')).toBe(false);

    mockLlm.assertNoSecretsLeaked();
    health.assertClean('ai-assistant:multi-target-exclude-confirm');
  });

  test('6. Backend permission lock blocks disabled moderation writes and shows clear refusal', async ({ page }) => {
    const health = attachHealthTracker(page);
    const cfg = await apiGet<Record<string, unknown> & { permissions: Record<string, unknown> }>(
      srv.url,
      '/api/assistant/config',
    );
    await apiPut(srv.url, '/api/assistant/config', {
      ...cfg,
      permissions: { ...cfg.permissions, read_only_lock: false, moderation_write: 'disabled' },
    });

    const before = await snapshotForumWrites(srv.url, 1001);
    let sawBlockedToolResult = '';
    mockLlm.clearRequests();
    mockLlm.setHandler((body) => {
      if ((body.tools?.length ?? 0) === 0) return null;
      const toolResults = getToolResults(body);
      if (toolResults.length === 0 && getLastUserText(body).includes('强行删除')) {
        return {
          kind: 'tool_calls',
          calls: [
            {
              id: 'call_blocked_del',
              name: 'delete_thread',
              arguments: { fid: 1001, tid: 3002, reason: '权限拦截测试' },
            },
          ],
        };
      }
      if (toolResults.length > 0) {
        sawBlockedToolResult = toolResults.map((m) => String(m.content ?? '')).join('\n');
        return {
          kind: 'text',
          text: '操作已被系统权限阻止：当前「吧务处置」权限已关闭，未执行删帖。',
        };
      }
      return null;
    });

    await waitForAppReady(page, srv.url);
    const drawer = await sendAssistantPrompt(page, '强行删除帖子 3002');

    await expect(drawer.getByText(/权限阻止|禁止|已关闭/).first()).toBeVisible({ timeout: 15_000 });
    await expect(drawer.locator('article[aria-label^="操作确认卡："]')).toHaveCount(0);

    // Backend must have rejected the write tool call (either stripped from tools list OR returned blocked tool result)
    const firstChat = mockLlm.chatRequests().find((r) => (r.jsonBody?.tools?.length ?? 0) > 0);
    const exposedToolNames = (firstChat?.jsonBody?.tools ?? []).map((t) => t.function?.name ?? '');
    const strippedByBackend = !exposedToolNames.includes('delete_thread');
    expect(
      strippedByBackend || /禁止|权限|关闭|disabled|denied|不允许/i.test(sawBlockedToolResult),
    ).toBe(true);

    const after = await snapshotForumWrites(srv.url, 1001);
    expect(after.postLogs.length).toBe(before.postLogs.length);
    expect(after.userLogs.length).toBe(before.userLogs.length);

    mockLlm.assertNoSecretsLeaked();
    health.assertClean('ai-assistant:permission-lock');
  });
});
