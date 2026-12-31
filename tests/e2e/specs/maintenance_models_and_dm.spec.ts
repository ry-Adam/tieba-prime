import { expect, test } from '../helpers/fixtures';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  FIXTURE_FORUM_NAME,
  FIXTURE_USER_NAME,
  SELECTORS,
  navigateToPage,
  openAssistant,
  openForum,
  openPalette,
  openProfileBySearch,
  openSettingsSection,
  openThread,
  startFreshServer,
  waitForAppReady,
  type FreshServerHandle,
  pickThreadMenuItem,
} from '../helpers/app';
import { attachHealthTracker, auditDomHealth } from '../helpers/dom-health';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(__dirname, '../../..');
const SCREENSHOTS_DIR = path.join(REPO_ROOT, 'docs/qa/screenshots');

function shotPath(name: string): string {
  fs.mkdirSync(SCREENSHOTS_DIR, { recursive: true });
  return path.join(SCREENSHOTS_DIR, name);
}

test.describe('定时维护、离线存档、动态模型配置与跨端私信 E2E 验收', () => {
  test('R8-1: 合规定时维护（零新增顶级菜单 + 防滥用校验 + 创建/列表/暂停/删除）', async ({ page }) => {
    let freshServer: FreshServerHandle | undefined;
    try {
      freshServer = await startFreshServer();
      const health = attachHealthTracker(page);
      await waitForAppReady(page, freshServer.url);

      // 捕获干净的 Mock 首页截图
      await page.waitForTimeout(300);
      await page.screenshot({ path: shotPath('round8-mock-home.png'), fullPage: false, animations: 'disabled' });

      // 验证顶栏无「定时维护 / 跨吧封禁 / 自动灌水 / 刷经验」顶级菜单
      const topbarText = await page.locator(SELECTORS.topbarNav).innerText();
      expect(topbarText).not.toMatch(/定时维护|定时顶贴|自动灌水|刷经验|跨吧封禁/);

      await openForum(page, FIXTURE_FORUM_NAME);
      const threadMain = await openThread(page);

      // 从帖子「更多操作」菜单打开「设为定时维护…」
      await threadMain.getByRole('button', { name: '更多操作', exact: true }).click();
      const menu = page.locator('[role="menu"]').first();
      await expect(menu).toBeVisible();
      const bumpMenuItem = menu.getByRole('menuitem', { name: /设为定时维护/ });
      await expect(bumpMenuItem).toBeVisible();
      await bumpMenuItem.click();

      const modal = page.getByRole('dialog', { name: '定时维护回帖' });
      await expect(modal).toBeVisible();
      // 严禁出现恶意术语
      const modalText = await modal.innerText();
      expect(modalText).not.toMatch(/灌水|水贴|刷经验|刷赞|刷粉|Confirm Token|C0\/C1\/C2/);
      expect(modalText).toContain('今日额度');
      expect(modalText).toContain('最低 6 小时');

      // 防滥用校验：少于 5 字符拒绝保存
      const firstTextarea = modal.locator('textarea').first();
      await firstTextarea.fill('顶');
      await modal.getByRole('button', { name: '启用计划' }).click();
      await expect(modal.getByRole('alert')).toContainText(/5|长度|字符|说明/);

      // 填写合规说明并创建任务
      await firstTextarea.fill('每周整理本帖最新攻略与索引目录，方便吧友查阅。');
      await modal.getByRole('button', { name: '加一条' }).click();
      await modal.locator('textarea').nth(1).fill('补充本帖常见问题汇总与参考链接更新说明。');
      await modal.getByRole('button', { name: '启用计划' }).click();

      // 创建后转为已存在任务态，显示「启用状态」开关与「删除计划」
      await expect(modal.getByText('启用状态')).toBeVisible();
      await expect(modal.getByRole('button', { name: '删除计划' })).toBeVisible();

      // 暂停任务
      const enableSwitch = modal.getByRole('switch', { name: '启用定时维护' });
      await expect(enableSwitch).toHaveAttribute('aria-checked', 'true');
      await enableSwitch.click();
      await expect(modal.getByText('已手动暂停，不会自动执行')).toBeVisible();

      // 进入管辖吧「更多管理 → 维护计划」，确认任务已出现在列表中
      await modal.getByRole('button', { name: '取消' }).click();
      await expect(modal).toBeHidden();
      const forumMain = await openForum(page, FIXTURE_FORUM_NAME);
      await forumMain.getByRole('radio', { name: '更多管理', exact: true }).click();
      await forumMain.getByRole('radio', { name: '维护计划', exact: true }).click();
      await expect(forumMain.getByText('已暂停', { exact: true })).toBeVisible();
      await expect(forumMain.getByText('雨后的老街，试试这组三张夜景').first()).toBeVisible();
      await forumMain.getByRole('radio', { name: '帖子', exact: true }).click();

      // 重新打开帖子并删除计划，验证清理完整
      const threadMain2 = await openThread(page);
      await threadMain2.getByRole('button', { name: '更多操作', exact: true }).click();
      await page.locator('[role="menu"]').first().getByRole('menuitem', { name: /设为定时维护/ }).click();
      const modal2 = page.getByRole('dialog', { name: '定时维护回帖' });
      await expect(modal2).toBeVisible();
      await modal2.getByRole('button', { name: '删除计划' }).click();
      await modal2.getByRole('button', { name: '确认删除' }).click();
      await expect(modal2).toBeHidden();

      await auditDomHealth(page, 'round8:scheduled-maintenance');
      health.assertClean('round8:scheduled-maintenance');
    } finally {
      if (freshServer) await freshServer.stop();
    }
  });

  test('R8-2: 4 模万能直达（本地存档 FTS 安全检索）+ 整帖图片包 ZIP 导出 + 离线存档面板', async ({ page }) => {
    let freshServer: FreshServerHandle | undefined;
    try {
      freshServer = await startFreshServer();
      const health = attachHealthTracker(page);
      await waitForAppReady(page, freshServer.url);

      // 1. 验证 CommandPalette 4 种模式及「本地存档」FTS5 保留字符防报错
      const palette = await openPalette(page);
      await expect(palette.getByRole('button', { name: '跳转贴吧' })).toBeVisible();
      await expect(palette.getByRole('button', { name: '本吧搜帖' })).toBeVisible();
      await expect(palette.getByRole('button', { name: '全站搜帖' })).toBeVisible();
      const archiveTab = palette.getByRole('button', { name: '本地存档' });
      await expect(archiveTab).toBeVisible();
      await archiveTab.click();

      const input = page.locator(SELECTORS.paletteInput);
      await expect(input).toHaveAttribute('placeholder', /归档/);
      // 测试特殊 FTS 保留字符不报错
      const [archiveSearchRes] = await Promise.all([
        page.waitForResponse((r) => r.url().includes('/api/archives/search') && r.request().method() === 'GET'),
        input.fill('夜景 "test"* (OR NOT)'),
      ]);
      expect(archiveSearchRes.status()).toBe(200);
      await page.keyboard.press('Escape');
      await expect(palette).toBeHidden();

      // 2. 打开帖子 → 增量同步/导出存档模态框 → 验证「打包整帖图片（ZIP）」请求与响应
      await openForum(page, FIXTURE_FORUM_NAME);
      const threadMain = await openThread(page);
      await pickThreadMenuItem(page, /离线存档 \/ 导出帖子/);

      const exportModal = page.getByRole('dialog', { name: '导出帖子存档' });
      await expect(exportModal).toBeVisible();
      await expect(exportModal.getByText('打包整帖图片（ZIP）')).toBeVisible();
      await expect(exportModal.getByRole('button', { name: '增量同步新楼层' })).toBeVisible();

      const [zipRes] = await Promise.all([
        page.waitForResponse((r) => r.url().includes('/export-images') && r.request().method() === 'POST'),
        exportModal.getByRole('button', { name: '下载图片包' }).click(),
      ]);
      // 真实后端在无外网/fixture 假图 URL 时返回 404 友好提示（绝不 500）
      expect([200, 404]).toContain(zipRes.status());
      await expect(exportModal.getByText(/导出|打包|图片/).first()).toBeVisible();

      // 3. 验证「我的收藏 → 离线存档」可正常打开且无报错
      await exportModal.getByRole('button', { name: '关闭' }).first().click();
      await page.locator(SELECTORS.accountMenuBtn).click();
      await page.locator('[role="menu"]').first().getByRole('menuitem', { name: '我的收藏' }).click();
      const bookmarksMain = page.locator('main[aria-label="我的收藏"]');
      await bookmarksMain.getByRole('radio', { name: /离线存档/ }).click();
      await expect(bookmarksMain.getByPlaceholder(/筛选本地已存档/)).toBeVisible();

      await auditDomHealth(page, 'round8:offline-archive-zip');
      if (zipRes.status() === 200) {
        health.assertClean('round8:offline-archive-zip');
      }
    } finally {
      if (freshServer) await freshServer.stop();
    }
  });

  test('R8-3: 阅读体验（Aa 弹窗 + 经典双栏切换 + AI 帮写 + 未配置助手引导）', async ({ page }) => {
    let freshServer: FreshServerHandle | undefined;
    try {
      freshServer = await startFreshServer();
      const health = attachHealthTracker(page);

      // 拦截模型列表模拟未配置模型状态，验证 AI 助手与 AI 帮写引导态
      await page.route('**/api/models/providers', async (route) => {
        if (route.request().method() === 'GET') {
          await route.fulfill({
            status: 200,
            contentType: 'application/json',
            body: JSON.stringify({ ok: true, data: [] }),
          });
          return;
        }
        await route.continue();
      });

      await waitForAppReady(page, freshServer.url);
      await openForum(page, FIXTURE_FORUM_NAME);
      const threadMain = await openThread(page);

      // 打开 Aa 排版与字号弹窗并切换「经典双栏」
      await pickThreadMenuItem(page, /阅读设置/);
      const popover = threadMain.getByTestId('reading-prefs-popover');
      await expect(popover).toBeVisible();
      await expect(popover.getByText('楼层布局')).toBeVisible();
      await expect(popover.getByText('图片大小')).toBeVisible();
      await popover.getByRole('radio', { name: '经典双栏' }).click();
      await expect(popover.getByRole('radio', { name: '经典双栏' })).toHaveAttribute('aria-checked', 'true');
      // 关闭弹窗并截图经典双栏看帖效果
      await page.keyboard.press('Escape');
      await expect(popover).toBeHidden();
      await page.waitForTimeout(200);
      await page.screenshot({ path: shotPath('round8-mock-thread-classic.png'), fullPage: false, animations: 'disabled' });

      // 再切换回现代单栏，验证状态可逆
      await pickThreadMenuItem(page, /阅读设置/);
      await popover.getByRole('radio', { name: '现代单栏' }).click();
      await expect(popover.getByRole('radio', { name: '现代单栏' })).toHaveAttribute('aria-checked', 'true');
      await page.keyboard.press('Escape');

      // 打开底部「AI 帮写」草稿弹窗（未配置模型时显示友好引导）
      await threadMain.getByRole('button', { name: /AI 帮写/ }).click();
      const draftModal = page.getByRole('dialog', { name: 'AI 帮写回复草稿' });
      await expect(draftModal).toBeVisible();
      await expect(draftModal.getByTestId('draft-reply-no-model')).toBeVisible();
      await expect(draftModal.getByText('还没有可用的模型接口')).toBeVisible();
      await expect(draftModal.getByRole('button', { name: '去配置模型接口' })).toBeVisible();
      await draftModal.getByRole('button', { name: '关闭' }).first().click();
      await expect(draftModal).toBeHidden();

      // 验证 AI 助手抽屉未配置模型时的引导态
      const drawer = await openAssistant(page);
      await expect(drawer.getByPlaceholder(/请先在「设置 → 模型」中配置/)).toBeVisible();
      await expect(drawer.getByRole('button', { name: '设置模型' }).first()).toBeVisible();

      await auditDomHealth(page, 'round8:reading-assistant');
      health.assertClean('round8:reading-assistant');
    } finally {
      if (freshServer) await freshServer.stop();
    }
  });

  test('R8-4: 动态模型配置（目录厂商芯片 + 5 档思考强度 + 克隆流程 + 零 InfoTip 堆砌）', async ({ page }) => {
    let freshServer: FreshServerHandle | undefined;
    try {
      freshServer = await startFreshServer();
      const health = attachHealthTracker(page);
      await waitForAppReady(page, freshServer.url);

      // 捕获 GET /api/models/catalog 响应，确认厂商芯片来自后端目录
      const catalogPromise = page.waitForResponse(
        (r) => r.url().includes('/api/models/catalog') && r.request().method() === 'GET',
      );
      const settingsMain = await openSettingsSection(page, '模型');
      const catalogRes = await catalogPromise;
      expect(catalogRes.status()).toBe(200);
      const catalogJson = (await catalogRes.json()) as {
        data?: { vendors?: Array<{ id: string; name: string }> };
      };
      const vendors = catalogJson.data?.vendors ?? [];
      expect(vendors.length).toBeGreaterThan(0);

      // 验证「模型」设置页没有大段灰色说明书堆砌，并截图
      await page.waitForTimeout(200);
      await page.screenshot({ path: shotPath('round8-mock-models.png'), fullPage: false, animations: 'disabled' });

      // 打开「添加模型」弹窗
      await settingsMain.getByRole('button', { name: '添加模型' }).first().click();
      const addModal = page.getByRole('dialog', { name: '添加模型' });
      await expect(addModal).toBeVisible();

      // 验证弹窗内 0 个 InfoTip（零多余问号气泡）
      await expect(addModal.locator('button[aria-label$="说明"]')).toHaveCount(0);

      // 验证后端目录中的前几个厂商按钮真实渲染
      for (const v of vendors.slice(0, 3)) {
        await expect(addModal.getByRole('button', { name: v.name, exact: true })).toBeVisible();
      }
      await expect(addModal.getByRole('button', { name: '自定义', exact: true })).toBeVisible();

      // 验证 5 档 ThinkingEffort 分段控件（自动 / 关闭 / 低 / 中 / 高）
      const effortGroup = addModal.getByRole('radiogroup', { name: '思考强度' });
      await expect(effortGroup).toBeVisible();
      for (const label of ['自动', '关闭', '低', '中', '高']) {
        await expect(effortGroup.getByRole('radio', { name: label, exact: true })).toBeVisible();
      }
      await effortGroup.getByRole('radio', { name: '高', exact: true }).click();
      await expect(effortGroup.getByRole('radio', { name: '高', exact: true })).toHaveAttribute('aria-checked', 'true');

      // 如果已有模型，验证克隆流程；否则关闭添加弹窗后确认空状态按钮正常
      const existingCloneBtn = settingsMain.getByRole('button', { name: /^克隆 / }).first();
      await addModal.getByRole('button', { name: '取消' }).click();
      await expect(addModal).toBeHidden();

      if ((await existingCloneBtn.count()) > 0) {
        await existingCloneBtn.click();
        const cloneModal = page.getByRole('dialog', { name: '克隆模型' });
        await expect(cloneModal).toBeVisible();
        await expect(cloneModal.locator('button[aria-label$="说明"]')).toHaveCount(0);
        await cloneModal.getByRole('button', { name: '取消' }).click();
      } else {
        // 创建一个本地免密钥 Ollama 模型后再测试克隆流程
        await settingsMain.getByRole('button', { name: '添加模型' }).first().click();
        await expect(addModal).toBeVisible();
        await addModal.locator('select').first().selectOption('ollama');
        await addModal.getByRole('textbox', { name: '名称', exact: true }).fill('测试本地模型');
        await addModal.getByRole('textbox', { name: '接口地址', exact: true }).fill('http://127.0.0.1:11434');
        await addModal.getByRole('textbox', { name: '模型', exact: true }).fill('qwen3:8b');
        await page.route('**/api/models/providers/*/test', async (route) => {
          await route.fulfill({
            status: 200,
            contentType: 'application/json',
            body: JSON.stringify({
              ok: true,
              data: { ok: true, latency_ms: 12, reply: 'ok', error: null, tried_urls: [], resolved_base_url: null, url_corrected: false },
            }),
          });
        });
        await addModal.getByRole('button', { name: '保存并测试' }).click();
        await expect(addModal).toBeHidden();

        const cloneBtn = settingsMain.getByRole('button', { name: /^克隆 测试本地模型/ });
        await expect(cloneBtn).toBeVisible();
        await cloneBtn.click();
        const cloneModal = page.getByRole('dialog', { name: '克隆模型' });
        await expect(cloneModal).toBeVisible();
        await expect(cloneModal.locator('button[aria-label$="说明"]')).toHaveCount(0);
        await cloneModal.getByRole('button', { name: '取消' }).click();
      }

      await auditDomHealth(page, 'round8:model-provider-modal');
      health.assertClean('round8:model-provider-modal');
    } finally {
      if (freshServer) await freshServer.stop();
    }
  });

  test('R8-5: SVIP 微徽章展示与非 SVIP 自愈式 30/90 天解锁（绝不锁死）', async ({ page }) => {
    let freshServer: FreshServerHandle | undefined;
    try {
      freshServer = await startFreshServer();
      const health = attachHealthTracker(page);

      // Case A: is_svip = true → Topbar / AccountsSection / ModeratePanel 均展示 SVIP 徽章
      await page.route('**/api/accounts', async (route) => {
        if (route.request().method() === 'GET') {
          const resp = await route.fetch();
          const json = (await resp.json()) as { data?: Array<Record<string, unknown>> };
          const patched = (json.data ?? []).map((a, idx) =>
            idx === 0 || a.is_default ? { ...a, is_svip: true, max_block_days: 90 } : a,
          );
          await route.fulfill({
            status: 200,
            contentType: 'application/json',
            body: JSON.stringify({ ...json, data: patched }),
          });
          return;
        }
        await route.continue();
      });

      await waitForAppReady(page, freshServer.url);
      await expect(page.getByTestId('topbar-svip-badge')).toBeVisible();
      await expect(page.getByTestId('topbar-svip-badge')).toHaveText('SVIP');

      await openSettingsSection(page, '账号');
      await expect(page.getByTestId('account-svip-badge').first()).toBeVisible();
      await expect(page.getByText('可封 90 天').first()).toBeVisible();

      const profileSvip = await openProfileBySearch(page, FIXTURE_USER_NAME);
      await profileSvip.getByRole('radio', { name: /管理 \/ 封禁/ }).click();
      await expect(profileSvip.getByText('SVIP')).toBeVisible();
      await expect(profileSvip.getByText('1~90 天')).toBeVisible();
      await expect(profileSvip.getByRole('button', { name: '30 天' })).toBeEnabled();
      await expect(profileSvip.getByRole('button', { name: '90 天' })).toBeEnabled();

      // Case B: is_svip = false → 无 SVIP 徽章，但 30 天 / 90 天依然可点击且显示自愈提示
      await page.unroute('**/api/accounts');
      await page.route('**/api/accounts', async (route) => {
        if (route.request().method() === 'GET') {
          const resp = await route.fetch();
          const json = (await resp.json()) as { data?: Array<Record<string, unknown>> };
          const patched = (json.data ?? []).map((a) => ({ ...a, is_svip: false, max_block_days: 10 }));
          await route.fulfill({
            status: 200,
            contentType: 'application/json',
            body: JSON.stringify({ ...json, data: patched }),
          });
          return;
        }
        await route.continue();
      });
      await page.route('**/api/users/*', async (route) => {
        if (route.request().method() === 'GET') {
          const resp = await route.fetch();
          const json = (await resp.json()) as {
            data?: { managed_forum_statuses?: Array<Record<string, unknown>> };
          };
          if (json.data?.managed_forum_statuses) {
            json.data.managed_forum_statuses = json.data.managed_forum_statuses.map((f) => ({
              ...f,
              max_block_days: 10,
            }));
          }
          await route.fulfill({
            status: 200,
            contentType: 'application/json',
            body: JSON.stringify(json),
          });
          return;
        }
        await route.continue();
      });

      await page.reload({ waitUntil: 'domcontentloaded' });
      await expect(page.locator(SELECTORS.topbarNav)).toBeVisible();
      await expect(page.getByTestId('topbar-svip-badge')).toHaveCount(0);

      const profileNonSvip = await openProfileBySearch(page, FIXTURE_USER_NAME);
      await profileNonSvip.getByRole('radio', { name: /管理 \/ 封禁/ }).click();
      const btn30 = profileNonSvip.getByRole('button', { name: '30 天' });
      const btn90 = profileNonSvip.getByRole('button', { name: '90 天' });
      await expect(btn30).toBeEnabled();
      await expect(btn90).toBeEnabled();
      await btn30.click();
      await expect(btn30).toHaveAttribute('aria-pressed', 'true');
      await expect(profileNonSvip.getByText('10 天以上需超级会员，提交成功将自动识别同步')).toBeVisible();
      await btn90.click();
      await expect(btn90).toHaveAttribute('aria-pressed', 'true');

      await auditDomHealth(page, 'round8:svip-self-heal');
      health.assertClean('round8:svip-self-heal');
    } finally {
      if (freshServer) await freshServer.stop();
    }
  });

  test('R8-6: 原生跨端私信（桌面 3 联系人 + 未读清除 + App 受限降级提示 + 移动端返回切换）', async ({ page }) => {
    let freshServer: FreshServerHandle | undefined;
    try {
      freshServer = await startFreshServer();
      const health = attachHealthTracker(page);
      await waitForAppReady(page, freshServer.url);

      // 桌面端：进入消息 → 私信 Tab
      const msgMain = await navigateToPage(page, 'messages');
      await msgMain.getByTestId('msg-tab-private').click();
      const pmPanel = msgMain;
      await expect(pmPanel.getByTestId('pm-contact-item').first()).toBeVisible();

      // 验证 3 个 mock 联系人渲染
      const unreadContact = pmPanel.getByRole('button', { name: /夜航星/ });
      const readContact = pmPanel.getByRole('button', { name: /云端旅人/ });
      const limitedContact = pmPanel.getByRole('button', { name: /旧版受限会话/ });
      await expect(unreadContact).toBeVisible();
      await expect(readContact).toBeVisible();
      await expect(limitedContact).toBeVisible();
      await expect(unreadContact).toContainText('2');

      // 点击未读联系人：气泡消息渲染 & 未读数清除
      await unreadContact.click();
      await expect(pmPanel.getByText('你好，刚才发的那篇攻略帖需要补充来源吗？')).toBeVisible();
      await expect(unreadContact.locator('span.bg-accent')).toHaveCount(0);

      // 截图桌面私信视图
      await page.waitForTimeout(200);
      await page.screenshot({ path: shotPath('round8-mock-pm-desktop.png'), fullPage: false, animations: 'disabled' });

      // 点击 App 受限联系人：渲染优雅的 limited_notice 提示卡片且零报错
      await limitedContact.click();
      await expect(pmPanel.getByText(/仅在贴吧 App 端同步/)).toBeVisible();

      await auditDomHealth(page, 'round8:private-messages-desktop');

      // 移动端窄屏视口（390x844）：验证列表 ↔ 会话与「返回」按钮切换
      await page.setViewportSize({ width: 390, height: 844 });
      await page.waitForTimeout(200);
      // 当前已选中受限会话 → 会话区可见、返回按钮可见
      const backBtn = pmPanel.getByRole('button', { name: '返回' });
      await expect(backBtn).toBeVisible();
      await backBtn.click();
      // 返回联系人列表
      await expect(unreadContact).toBeVisible();
      await expect(backBtn).toBeHidden();
      // 再次点击联系人进入会话并截图移动端私信视图
      await unreadContact.click();
      await expect(backBtn).toBeVisible();
      await expect(pmPanel.getByText('你好，刚才发的那篇攻略帖需要补充来源吗？')).toBeVisible();
      await page.waitForTimeout(200);
      await page.screenshot({ path: shotPath('round8-mock-pm-mobile.png'), fullPage: false, animations: 'disabled' });

      await auditDomHealth(page, 'round8:private-messages-mobile');
      health.assertClean('round8:private-messages');
    } finally {
      if (freshServer) await freshServer.stop();
    }
  });
});
