import { type Page } from '@playwright/test';
import { expect, test } from '../helpers/fixtures';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  FIXTURE_FORUM_NAME,
  FIXTURE_USER_NAME,
  SELECTORS,
  applyThemePreference,
  closeAssistant,
  closePalette,
  closeProfile,
  closeSidebarDrawer,
  navigateToPage,
  openAssistant,
  openForum,
  openPalette,
  openProfileBySearch,
  openSettingsSection,
  openSidebarDrawer,
  openThread,
  switchTheme,
  waitForAppReady,
  waitForDossierReady,
} from '../helpers/app';
import {
  attachHealthTracker,
  auditDomHealth,
  waitForHomeDigestSettled,
  type DomAuditResult,
} from '../helpers/dom-health';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const ARTIFACTS_ROOT = path.resolve(__dirname, '../artifacts');
const SHOTS_ROOT = path.join(ARTIFACTS_ROOT, 'screenshots');
const HEALTH_REPORT_PATH = path.join(ARTIFACTS_ROOT, 'visual-health-report.json');

interface ViewHealthEntry {
  group: string;
  label: string;
  file: string;
  ok: boolean;
  error?: string;
  metrics?: DomAuditResult;
}

const groupHealthBuckets = new Map<string, ViewHealthEntry[]>();

function flushVisualHealthReport(group: string): void {
  fs.mkdirSync(ARTIFACTS_ROOT, { recursive: true });
  const entries = groupHealthBuckets.get(group) ?? [];
  const sidecarPath = path.join(ARTIFACTS_ROOT, `.visual-health-${group}.json`);
  const tmpSidecar = `${sidecarPath}.${process.pid}.tmp`;
  fs.writeFileSync(tmpSidecar, JSON.stringify(entries, null, 2), 'utf8');
  fs.renameSync(tmpSidecar, sidecarPath);

  const allViews: ViewHealthEntry[] = [];
  for (const name of fs.readdirSync(ARTIFACTS_ROOT).sort()) {
    if (!name.startsWith('.visual-health-') || !name.endsWith('.json')) continue;
    try {
      const parsed = JSON.parse(
        fs.readFileSync(path.join(ARTIFACTS_ROOT, name), 'utf8'),
      ) as ViewHealthEntry[];
      if (Array.isArray(parsed)) allViews.push(...parsed);
    } catch {
      // 忽略并发写入瞬间的不完整读取，下一次 flush 会补齐
    }
  }

  const summary = {
    brokenImages: 0,
    externalImgIssues: 0,
    stuckAvatars: 0,
    missingFallbackMonograms: 0,
    clippedTabs: 0,
    forbiddenTerms: 0,
    dirtyTextSamples: 0,
    rawEnumLeaks: 0,
    nativeDialogCalls: 0,
    smallTouchTargets: 0,
    horizontalOverflowViews: 0,
    occludedButtons: 0,
  };
  let passedViews = 0;
  let failedViews = 0;
  for (const v of allViews) {
    if (v.ok) passedViews += 1;
    else failedViews += 1;
    const m = v.metrics;
    if (!m) continue;
    summary.brokenImages += m.brokenImages.length;
    summary.externalImgIssues += m.externalImgIssues.length;
    summary.stuckAvatars += m.stuckAvatars.length;
    summary.missingFallbackMonograms += m.missingFallbackMonograms.length;
    summary.clippedTabs += m.clippedTabs.length;
    summary.forbiddenTerms += m.forbiddenTerms.length;
    summary.dirtyTextSamples += m.dirtyTextSamples.length;
    summary.rawEnumLeaks += m.rawEnumLeaks.length;
    summary.nativeDialogCalls += m.nativeDialogCalls.length;
    summary.smallTouchTargets += m.smallTouchTargets.length;
    summary.occludedButtons += m.occludedButtons.length;
    if (m.horizontalOverflowPx > 2) summary.horizontalOverflowViews += 1;
  }

  const payload = {
    generatedAt: new Date().toISOString(),
    totalViews: allViews.length,
    passedViews,
    failedViews,
    summary,
    views: allViews,
  };
  const tmpReport = `${HEALTH_REPORT_PATH}.${process.pid}.tmp`;
  fs.writeFileSync(tmpReport, JSON.stringify(payload, null, 2), 'utf8');
  fs.renameSync(tmpReport, HEALTH_REPORT_PATH);
}

async function snap(page: Page, group: string, filename: string, label: string): Promise<void> {
  const bucket = groupHealthBuckets.get(group) ?? [];
  groupHealthBuckets.set(group, bucket);
  try {
    const metrics = await auditDomHealth(page, `${group}:${label}`, { strictExternalImages: false });
    bucket.push({ group, label, file: `${group}/${filename}`, ok: true, metrics });
  } catch (err) {
    bucket.push({
      group,
      label,
      file: `${group}/${filename}`,
      ok: false,
      error: err instanceof Error ? err.message : String(err),
    });
    throw err;
  } finally {
    flushVisualHealthReport(group);
  }
  const dir = path.join(SHOTS_ROOT, group);
  fs.mkdirSync(dir, { recursive: true });
  await page.screenshot({
    path: path.join(dir, filename),
    fullPage: false,
    animations: 'disabled',
  });
}

/** 拦截 /api/assistant/chat/stream 返回含待确认写操作卡片的真实 SSE 流，用于稳定验证 ConfirmCard 视觉态 */
async function mockAssistantConfirmSse(page: Page): Promise<void> {
  await page.route('**/api/models/providers', async (route) => {
    if (route.request().method() !== 'GET') return route.fallback();
    await route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify({
        ok: true,
        data: [
          {
            id: 'e2e-mock-provider',
            name: '本地测试模型',
            protocol: 'open_ai_compat',
            base_url: 'http://127.0.0.1:11434/v1',
            model_name: 'mock-model',
            has_api_key: false,
            api_key_masked: '',
            extra_headers: {},
            max_tokens: 1024,
            temperature: 0.2,
            timeout_secs: 30,
            enabled: true,
            updated_at: new Date().toISOString(),
          },
        ],
      }),
    });
  });
  await page.route('**/api/assistant/chat/stream', async (route) => {
    const token = 'fixture-visual-confirm-token';
    const card = {
      token,
      action_name: 'block_user',
      domain: 'moderation_write',
      title: '封禁 小纸船 3 天',
      summary: '在「城市漫游吧」执行封禁 3 天',
      payload: { target_name: '小纸船', forum_name: '城市漫游', days: 3, reason: '重复发布引流广告' },
      status: 'pending',
      expires_at: new Date(Date.now() + 5 * 60_000).toISOString(),
    };
    const body = [
      `event: content_delta\ndata: ${JSON.stringify({ type: 'content_delta', delta: '已为你核查「小纸船」近期发言记录，如需封禁 3 天请在下方操作确认卡点击确认。' })}\n\n`,
      `event: confirm_card\ndata: ${JSON.stringify({ type: 'confirm_card', card })}\n\n`,
      `event: done\ndata: ${JSON.stringify({ type: 'done', session_id: 'fixture-session-visual' })}\n\n`,
    ].join('');
    await route.fulfill({
      status: 200,
      contentType: 'text/event-stream; charset=utf-8',
      body,
    });
  });
}

test.describe('40+ 全状态视觉回归矩阵（Desktop / Compact / Mobile × Light / Dark）', () => {
  test('Desktop 1440×900 完整状态矩阵 D01–D18', async ({ page }, testInfo) => {
    const project = testInfo.project.name;
    test.skip(project !== 'desktop-light' && project !== 'desktop-dark', '仅在 desktop-light / desktop-dark 执行');
    test.setTimeout(90_000);

    const isDark = project === 'desktop-dark';
    const group = isDark ? 'desktop-dark' : 'desktop-light';
    const health = attachHealthTracker(page);
    await applyThemePreference(page, isDark ? 'dark' : 'light');
    await mockAssistantConfirmSse(page);

    await waitForAppReady(page);

    // D01: 逛贴首页（等待各吧新动态加载完成）
    await waitForHomeDigestSettled(page);
    await snap(page, group, 'D01-home-feed.png', 'D01-home');

    // D02: 管辖吧信息流（含帖子/封禁/申诉/日志/巡检分段与排序）
    const forumMain = await openForum(page, FIXTURE_FORUM_NAME);
    await expect(forumMain.locator('article').first()).toBeVisible();
    await snap(page, group, 'D02-forum-feed.png', 'D02-forum-feed');

    // D03: 贴吧巡检控制面
    const forumSeg = forumMain.getByRole('radiogroup', { name: '贴吧内容' });
    await forumSeg.getByRole('radio', { name: /巡检/ }).click();
    await expect(forumMain.getByRole('button', { name: /现在巡检一次|正在巡检/ })).toBeVisible();
    await snap(page, group, 'D03-forum-patrol.png', 'D03-forum-patrol');
    await forumSeg.getByRole('radio', { name: /帖子/ }).click();
    await expect(forumMain.locator('article').first()).toBeVisible();

    // D04: 帖子详情（含首楼多图宫格 & 展开楼中楼）
    const threadMain = await openThread(page);
    const expandReplyBtn = threadMain.getByRole('button', { name: /展开.*条回复|还有 \d+ 条回复/ }).first();
    if (await expandReplyBtn.isVisible()) {
      await expandReplyBtn.click();
    }
    await snap(page, group, 'D04-thread-detail-replies.png', 'D04-thread-detail');

    // D05: 图片灯箱打开态
    const firstImgBtn = threadMain.locator('article[data-pid] button:has(img)').first();
    if (await firstImgBtn.isVisible()) {
      await firstImgBtn.click();
      const lightbox = page.locator('dialog[aria-label="看图"]');
      if (await lightbox.isVisible()) {
        await snap(page, group, 'D05-thread-lightbox.png', 'D05-lightbox');
        await page.keyboard.press('Escape');
        await expect(lightbox).toBeHidden();
      }
    }

    // D06: Cmd+K 万能直达多源搜索结果
    const palette = await openPalette(page);
    await page.locator(SELECTORS.paletteInput).fill(FIXTURE_USER_NAME);
    await expect(palette.getByRole('option', { name: new RegExp(FIXTURE_USER_NAME) }).first()).toBeVisible();
    await snap(page, group, 'D06-command-palette-search.png', 'D06-palette');
    await closePalette(page);

    // D07: 个人档案 — 足迹与分布图表（12周热力图 + 24h 作息 + 查发帖）
    const profileDrawer = await openProfileBySearch(page, FIXTURE_USER_NAME);
    await waitForDossierReady(profileDrawer);
    await snap(page, group, 'D07-profile-dossier-charts.png', 'D07-profile-dossier');

    // D08: 个人档案 — 原位管理 / 封禁（90 天）
    await profileDrawer.getByRole('button', { name: '管理 / 封禁' }).click();
    await snap(page, group, 'D08-profile-moderate-90d.png', 'D08-profile-moderate');
    await closeProfile(page, 'button');

    // D09: 待审箱（富信息审核卡）
    await navigateToPage(page, 'inbox');
    await snap(page, group, 'D09-inbox-review.png', 'D09-inbox');

    // D10: 批量与循封 — 批量识别预览
    const batchMain = await navigateToPage(page, 'batch');
    await batchMain.locator('textarea').first().fill('1234567893\n1234567890');
    await batchMain.getByRole('button', { name: '识别名单' }).click();
    await expect(batchMain.getByText(/可封禁|已保护吧务/).first()).toBeVisible();
    await snap(page, group, 'D10-batch-preview.png', 'D10-batch-preview');

    // D11: 批量与循封 — 循环封禁任务卡片
    await batchMain.getByRole('radiogroup', { name: '封禁方式' }).getByRole('radio', { name: /循环封禁/ }).click();
    await snap(page, group, 'D11-loop-ban-cards.png', 'D11-loop-ban');

    // D12: 规则与巡检 — 策略方案 + 右侧规则试跑结果
    const rulesMain = await navigateToPage(page, 'rules');
    const testPanel = rulesMain.locator('section[aria-label="规则试跑与效果预览"]');
    await testPanel.locator('textarea').first().fill('薇伩 1-3-8-0-0-1-3-8-0-0-0 加好友领资料');
    const modelCheckbox = testPanel.locator('input[type="checkbox"]').first();
    if (await modelCheckbox.isVisible() && (await modelCheckbox.isChecked())) await modelCheckbox.uncheck();
    await testPanel.getByRole('button', { name: /试跑/ }).click();
    await expect(testPanel.locator('[role="status"]').first()).toBeVisible();
    await snap(page, group, 'D12-rules-live-test.png', 'D12-rules-test');

    // D13: 规则与巡检 — 吧规词库 / 文本清洗
    await rulesMain.getByRole('tab', { name: /词库/ }).click();
    await snap(page, group, 'D13-rules-lore-cleaners.png', 'D13-rules-lore');

    // D14: 全局 AI 助手抽屉 — 真实 SSE 对话 + 操作确认卡（ConfirmCard）
    const assistant = await openAssistant(page);
    const input = assistant.getByRole('textbox', { name: '问助手' });
    await input.fill('帮我评估一下小纸船并准备封禁 3 天');
    await assistant.getByRole('button', { name: '发送' }).click();
    await expect(assistant.getByText(/封禁 小纸船 3 天|确认/).first()).toBeVisible({ timeout: 8_000 });
    await snap(page, group, 'D14-assistant-confirm-card.png', 'D14-assistant-confirm');
    await closeAssistant(page, 'button');

    // D15–D18: 设置中心全 6 个子标签（账号 / 模型 / AI 助手 / 提醒 / 连接与外观 / 操作记录）
    await openSettingsSection(page, '账号');
    await snap(page, group, 'D15-settings-accounts.png', 'D15-settings-accounts');

    await openSettingsSection(page, '模型');
    await snap(page, group, 'D16-settings-models-cache.png', 'D16-settings-models');

    await openSettingsSection(page, 'AI 助手');
    await snap(page, group, 'D17-settings-assistant-perms.png', 'D17-settings-assistant');

    await openSettingsSection(page, '提醒');
    await snap(page, group, 'D18-settings-notify-history.png', 'D18-settings-notify');

    // 补充验证连接与外观 & 操作记录（顺带写入 D19/D20，保证 6 个设置页 100% 实拍覆盖）
    await openSettingsSection(page, '外观与连接');
    await snap(page, group, 'D19-settings-appearance.png', 'D19-settings-appearance');

    await openSettingsSection(page, '操作记录');
    await snap(page, group, 'D20-settings-audit-log.png', 'D20-settings-audit');

    // D21 & D21b: Round 3 消息中心 — 回复我的 & 私信诚实回退卡片
    const msgMain = await navigateToPage(page, 'messages');
    await msgMain.getByTestId('msg-tab-replies').click();
    await expect(msgMain.getByTestId('msg-item').first()).toBeVisible();
    await snap(page, group, 'D21-messages-replies.png', 'D21-messages-replies');

    await msgMain.getByTestId('msg-tab-private').click();
    await expect(msgMain.getByTestId('pm-contact-item').first()).toBeVisible();
    await snap(page, group, 'D21b-messages-dm.png', 'D21b-messages-dm');

    await page.unroute('**/api/assistant/chat/stream');
    health.assertClean(`visual_matrix:${group}`);
  });

  test('Compact 1024×768 紧凑布局矩阵 C01–C04', async ({ page }, testInfo) => {
    test.skip(testInfo.project.name !== 'compact-1024', '仅在 compact-1024 执行');
    test.setTimeout(60_000);

    const group = 'compact';
    const health = attachHealthTracker(page);
    await applyThemePreference(page, 'light');
    await waitForAppReady(page);

    // C01: 1024px 首页（等待各吧新动态加载完成）
    await waitForHomeDigestSettled(page);
    await snap(page, group, 'C01-home-split-1024.png', 'C01-home');

    // C02: Round 4 1024px split view（侧栏保持 0px 隐藏 + <main> 全宽无遮挡 + 左右分屏完整可见 3 图宫格）
    await openForum(page, FIXTURE_FORUM_NAME);
    await openThread(page);
    const splitBtn = page.getByRole('button', { name: '左右分屏' });
    if ((await splitBtn.getAttribute('aria-pressed')) !== 'true') {
      await splitBtn.click();
    }
    await expect(splitBtn).toHaveAttribute('aria-pressed', 'true');
    const sidebar = page.locator(SELECTORS.sidebar);
    await expect(sidebar).toHaveAttribute('data-sidebar-mode', 'hidden');
    expect(await sidebar.boundingBox(), '1024px 分屏下侧栏应为 0px 隐藏态').toBeNull();
    const leftPaneBox = await page.locator('main:not(.hidden)').first().boundingBox();
    expect(leftPaneBox?.x ?? 999, '1024px 分屏左栏应贴齐视口左边缘 x=0').toBeLessThanOrEqual(1);
    const compactThread = page.locator('main:not(.hidden)').filter({ has: page.locator('article[data-pid]') }).last();
    // 主楼是独立区块，三图宫格在主楼里
    const threadImgs = compactThread.getByTestId('thread-op-section').locator('button[aria-label*="图"]:has(img)');
    await expect(threadImgs.first()).toBeVisible();
    const imgCount = await threadImgs.count();
    expect(imgCount, 'C02 应包含 3 图宫格').toBeGreaterThanOrEqual(3);
    const firstBox = await threadImgs.nth(0).boundingBox();
    const lastBox = await threadImgs.nth(Math.min(imgCount - 1, 2)).boundingBox();
    expect(firstBox && lastBox, 'C02 三图均应在视口内有有效尺寸').toBeTruthy();
    if (firstBox && lastBox) {
      expect(lastBox.x + lastBox.width, 'C02 右侧配图不得被截断出视口').toBeLessThanOrEqual(1024);
    }
    await snap(page, group, 'C02-thread-split-1024.png', 'C02-thread-split');
    await splitBtn.click();
    await expect(splitBtn).toHaveAttribute('aria-pressed', 'false');

    // C03: 规则与巡检（验证 @4xl 容器断点布局）
    await navigateToPage(page, 'rules');
    await snap(page, group, 'C03-rules-panel-1024.png', 'C03-rules');

    // C04: 设置 → 模型 深色紧凑布局
    await switchTheme(page, 'dark');
    await openSettingsSection(page, '模型');
    await snap(page, group, 'C04-settings-models-1024.png', 'C04-settings-models-dark');

    health.assertClean('visual_matrix:compact-1024');
  });

  test('Mobile 390×844 完整状态矩阵 M01–M13', async ({ page }, testInfo) => {
    const project = testInfo.project.name;
    test.skip(project !== 'mobile-light' && project !== 'mobile-dark', '仅在 mobile-light / mobile-dark 执行');
    test.setTimeout(90_000);

    const isDark = project === 'mobile-dark';
    const group = isDark ? 'mobile-dark' : 'mobile-light';
    const health = attachHealthTracker(page);
    await applyThemePreference(page, isDark ? 'dark' : 'light');
    await mockAssistantConfirmSse(page);

    await waitForAppReady(page);

    // M01/M02: 移动端逛贴首页（等待各吧新动态加载完成）
    await waitForHomeDigestSettled(page);
    await snap(page, group, 'M01-home.png', 'M01-home');

    // M03: 移动端管辖吧信息流
    const forumMain = await openForum(page, FIXTURE_FORUM_NAME);
    await expect(forumMain.locator('article').first()).toBeVisible();
    await snap(page, group, 'M03-forum-feed.png', 'M03-forum-feed');

    // M04: 移动端帖子详情
    const threadMain = await openThread(page);
    await snap(page, group, 'M04-thread-detail.png', 'M04-thread-detail');

    // M05: 移动端图片灯箱
    const firstImgBtn = threadMain.locator('article[data-pid] button:has(img)').first();
    if (await firstImgBtn.isVisible()) {
      await firstImgBtn.click();
      const lightbox = page.locator('dialog[aria-label="看图"]');
      if (await lightbox.isVisible()) {
        await snap(page, group, 'M05-thread-lightbox.png', 'M05-lightbox');
        await page.keyboard.press('Escape');
        await expect(lightbox).toBeHidden();
      }
    }

    // M06: 移动端个人档案（足迹图表）
    const profileDrawer = await openProfileBySearch(page, FIXTURE_USER_NAME);
    await waitForDossierReady(profileDrawer);
    await snap(page, group, 'M06-profile-dossier.png', 'M06-profile-dossier');

    // M07: 移动端个人档案（管理 / 封禁）
    await profileDrawer.getByRole('button', { name: '管理 / 封禁' }).click();
    await snap(page, group, 'M07-profile-moderate.png', 'M07-profile-moderate');
    await closeProfile(page, 'button');

    // Round 4 移动端帖子详情页自动隐藏底部 MobileBar，点击顶栏「返回」后恢复再进入 M08
    await page.getByTestId('mobile-back-btn').filter({ visible: true }).first().click();
    await expect(page.locator(SELECTORS.mobileBottomNav)).toBeVisible();

    // M08: 移动端待审箱
    await navigateToPage(page, 'inbox');
    await snap(page, group, 'M08-inbox.png', 'M08-inbox');

    // M09: 移动端规则与巡检（含试跑区垂直堆叠）
    await navigateToPage(page, 'rules');
    await snap(page, group, 'M09-rules.png', 'M09-rules');

    // M10: 移动端批量与循封
    await navigateToPage(page, 'batch');
    await snap(page, group, 'M10-batch.png', 'M10-batch');

    // M11: 移动端 AI 助手操作确认卡
    const assistant = await openAssistant(page);
    await assistant.getByRole('textbox', { name: '问助手' }).fill('评估并封禁 3 天');
    await assistant.getByRole('button', { name: '发送' }).click();
    await expect(assistant.getByText(/封禁 小纸船 3 天|确认/).first()).toBeVisible({ timeout: 8_000 });
    await snap(page, group, 'M11-assistant-confirm.png', 'M11-assistant-confirm');
    await closeAssistant(page, 'button');

    // M12: 移动端设置 — 账号与提醒
    await openSettingsSection(page, '账号');
    await snap(page, group, 'M12-settings-accounts.png', 'M12-settings-accounts');

    // M13: 移动端设置 — 连接与外观
    await openSettingsSection(page, '外观与连接');
    await snap(page, group, 'M13-settings-appearance.png', 'M13-settings-appearance');

    // M14: 移动端消息中心（回复我的）
    const mobileMsg = await navigateToPage(page, 'messages');
    await expect(mobileMsg.getByTestId('msg-tab-notices')).toHaveAttribute('aria-selected', 'true');
    await expect(mobileMsg.getByTestId('msg-tab-private')).toBeVisible();
    for (const key of ['agree', 'replies', 'mentions', 'fans', 'bazhu']) {
      await expect(mobileMsg.getByTestId(`msg-tab-${key}`)).toBeVisible();
    }
    await snap(page, group, 'M14-messages-overview.png', 'M14-messages-overview');
    await mobileMsg.getByTestId('msg-tab-replies').click();
    await expect(mobileMsg.getByTestId('msg-item').first()).toBeVisible();
    await snap(page, group, 'M14-messages-mobile.png', 'M14-messages-mobile');

    await page.unroute('**/api/assistant/chat/stream');
    health.assertClean(`visual_matrix:${group}`);
  });

  test('Round 4 贴吧原生布局专项矩阵 R4-D01..D06 & R4-M01..M05', async ({ page }, testInfo) => {
    test.skip(testInfo.project.name !== 'desktop-light', '统一在 desktop-light 中编排多视口采集 Round 4 contact sheet');
    test.setTimeout(90_000);

    const group = 'round4';
    const health = attachHealthTracker(page, {
      // 若紧随 R4-04 复用同一服务端触发回放冷却限流（HTTP 429），脚本会自动等待冷却并重试
      allowApiStatus: (status, url) => status === 429 && url.includes('/api/rules/replay'),
      allowConsoleError: (text) => text.includes('status of 429'),
    });
    await applyThemePreference(page, 'light');

    // R4-D01: 1440px Home 0px 隐藏侧栏
    await page.setViewportSize({ width: 1440, height: 900 });
    await waitForAppReady(page);
    await waitForHomeDigestSettled(page);
    await snap(page, group, 'R4-D01-home-hidden-1440.png', 'R4-D01-home-0px');

    // R4-D02: 1440px 抽屉打开
    await openSidebarDrawer(page);
    await snap(page, group, 'R4-D02-drawer-open-1440.png', 'R4-D02-drawer-open');
    await closeSidebarDrawer(page, 'backdrop');

    // R4-D03: 1279px Forum（右侧贴吧信息卡自动收起）
    await page.setViewportSize({ width: 1279, height: 800 });
    await openForum(page, FIXTURE_FORUM_NAME);
    await expect(page.locator(SELECTORS.forumInfoRail)).toBeHidden();
    await snap(page, group, 'R4-D03-forum-1279.png', 'R4-D03-forum-1279');

    // R4-D04: 1440px Forum + 右侧贴吧信息卡（先抓图保证接触表完整，最后再做严格断言以防 BUG-R4-07 阻断后续截图）
    await page.setViewportSize({ width: 1440, height: 900 });
    const forumInfoRailVisibleAt1440 = await page.locator(SELECTORS.forumInfoRail).isVisible();
    await snap(page, group, 'R4-D04-forum-info-rail-1440.png', 'R4-D04-forum-rail');

    // R4-D05: 1440px Thread 黄金阅读列
    await openThread(page);
    await snap(page, group, 'R4-D05-thread-golden-1440.png', 'R4-D05-thread-golden');

    // R4-D06: 1440px Rules Q2 Replay Diff + 3 档灵敏度
    const rulesMain = await navigateToPage(page, 'rules');
    const patrolRadio = rulesMain.getByRole('radio', { name: /巡检|吧务/ }).first();
    if (await patrolRadio.isVisible()) await patrolRadio.click();
    const replayBtn = rulesMain.getByTestId('rules-replay-btn');
    if (await replayBtn.isVisible()) {
      await replayBtn.click();
      const summary = rulesMain.getByTestId('replay-summary');
      const cooldown = rulesMain.getByTestId('replay-cooldown-notice');
      await expect(summary.or(cooldown)).toBeVisible({ timeout: 10_000 });
      if (await cooldown.isVisible()) {
        const text = (await cooldown.textContent()) ?? '';
        const match = text.match(/(\d+)\s*秒/);
        const waitMs = (match ? Number(match[1]) : 5) * 1000 + 600;
        await page.waitForTimeout(waitMs);
        await replayBtn.click();
      }
      await expect(summary).toBeVisible({ timeout: 10_000 });
    }
    await snap(page, group, 'R4-D06-rules-replay-1440.png', 'R4-D06-rules-replay');

    // 切换移动端 390×844 采集 R4-M01..M05（清空默认与账号作用域工作区会话避免 reload 停留在 rules）
    await page.evaluate(() => {
      for (const k of Object.keys(window.localStorage)) {
        if (k === 'tp.workspace' || k.endsWith('.workspace') || k.endsWith(':workspace')) {
          window.localStorage.removeItem(k);
        }
      }
    });
    await page.setViewportSize({ width: 390, height: 844 });
    await waitForAppReady(page);
    await waitForHomeDigestSettled(page);
    await snap(page, group, 'R4-M01-mobile-home-390.png', 'R4-M01-mobile-home');

    // R4-M02: 390px 贴吧列表（校验首帖标题首屏可见 y < 460）
    const mForum = await openForum(page, FIXTURE_FORUM_NAME);
    const firstPostHeading = mForum.locator('article h3, article [role="button"], article a').first();
    await expect(firstPostHeading).toBeVisible();
    const headingBox = await firstPostHeading.boundingBox();
    expect(headingBox?.y ?? 999, 'R4-M02: 390px 手机端贴吧首帖标题应在 y < 460 首屏内').toBeLessThan(460);
    await snap(page, group, 'R4-M02-mobile-forum-390.png', 'R4-M02-mobile-forum');

    // R4-M03: 390px 帖子详情（悬浮快捷回复栏可见 + 底部 MobileBar 自动隐藏）
    const mThread = await openThread(page);
    await expect(mThread.locator(SELECTORS.threadQuickReplyBar)).toBeVisible();
    await expect(page.locator(SELECTORS.mobileBottomNav)).toHaveCount(0);
    await snap(page, group, 'R4-M03-mobile-thread-390.png', 'R4-M03-mobile-thread');

    // R4-M04: 390px 消息中心（MobileBar 恢复）
    await page.getByTestId('mobile-back-btn').filter({ visible: true }).first().click();
    await expect(page.locator(SELECTORS.mobileBottomNav)).toBeVisible();
    const mMsg = await navigateToPage(page, 'messages');
    await mMsg.getByTestId('msg-tab-replies').click();
    await expect(mMsg.getByTestId('msg-item').first()).toBeVisible();
    await snap(page, group, 'R4-M04-mobile-messages-390.png', 'R4-M04-mobile-messages');

    // R4-M05: 390px 深色首页
    await navigateToPage(page, 'home');
    const mobileHomeMain = page.locator('main[aria-label="首页"]');
    if (!(await mobileHomeMain.isVisible())) {
      await page.locator(SELECTORS.mobileBottomNav).getByTestId('nav-item-home').click();
    }
    await expect(mobileHomeMain).toBeVisible();
    await expect(mobileHomeMain.locator(SELECTORS.homeRecommendFeed).or(mobileHomeMain.locator(SELECTORS.homeFrequentForums)).first()).toBeVisible();
    await switchTheme(page, 'dark');
    await waitForHomeDigestSettled(page);
    await snap(page, group, 'R4-M05-mobile-dark-home-390.png', 'R4-M05-mobile-dark');

    health.assertClean(`visual_matrix:${group}`);
    expect(
      forumInfoRailVisibleAt1440,
      'BUG-R4-07: 1440px 视口下 forum-info-rail 必须可见（当前 ForumView 外层 max-w-[1080px] 导致 @min-[1120px]:block 永不生效）',
    ).toBe(true);
  });
});
