import { type Page } from '@playwright/test';
import { expect, test } from '../helpers/fixtures';
import {
  FIXTURE_FORUM_NAME,
  FIXTURE_USER_NAME,
  SELECTORS,
  navigateToPage,
  openForum,
  openProfileBySearch,
  openSettingsSection,
  openThread,
  startFreshServer,
  waitForAppReady,
  type FreshServerHandle,
  pickThreadMenuItem,
} from '../helpers/app';
import { attachHealthTracker, auditDomHealth } from '../helpers/dom-health';

async function readFixtureForums(page: Page) {
  return page.evaluate(async () => {
    const res = await fetch('/api/forums');
    const env = (await res.json()) as {
      data?: Array<{ fid: number; fname: string; bawu_role: string }>;
    };
    return env.data ?? [];
  });
}

async function readFixtureDefaultAccountId(page: Page) {
  return page.evaluate(async () => {
    const res = await fetch('/api/accounts');
    const env = (await res.json()) as {
      data?: Array<{ id: string; is_default: boolean }>;
    };
    const list = env.data ?? [];
    return list.find((a) => a.is_default)?.id ?? list[0]?.id ?? '';
  });
}

test.describe('一键签到、导出存档、黑名单同步与账号整理 E2E 验收', () => {
  test('R7-PKG1: 首页安静「一键签到」→ 完成态徽标 → 明细弹窗 & 设置页定时签到保存', async ({ page }) => {
    const server = await startFreshServer();
    try {
    const health = attachHealthTracker(page);
    await waitForAppReady(page, server.url);
    const forums = await readFixtureForums(page);
    const accountId = await readFixtureDefaultAccountId(page);
    expect(forums.length, 'fixture 应至少存在一个贴吧').toBeGreaterThan(0);
    expect(accountId.length, 'fixture 应至少存在一个账号').toBeGreaterThan(0);

    const today = '2026-12-29';
    let signCalled = false;
    let savedConfig: Record<string, unknown> = {
      account_id: accountId,
      auto_sign_enabled: false,
      daily_hour_cst: 8,
      daily_minute_cst: 15,
      retry_on_failure: true,
      notify_daily_summary: true,
      paused_reason: null,
      updated_at: today,
    };

    await page.route('**/api/sign/status*', async (route) => {
      await route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({
          ok: true,
          data: [
            {
              account_id: accountId,
              account_label: '测试账号',
              sign_date_cst: today,
              total_forums: forums.length,
              signed_count: signCalled ? forums.length : 0,
              already_signed_count: 0,
              failed_count: 0,
              skipped_count: 0,
              pending_count: signCalled ? 0 : forums.length,
              config: savedConfig,
            },
          ],
        }),
      });
    });

    await page.route('**/api/sign/all', async (route) => {
      signCalled = true;
      await route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({
          ok: true,
          data: [
            {
              account_id: accountId,
              sign_date_cst: today,
              total: forums.length,
              signed: forums.length,
              already_signed: 0,
              failed: 0,
              skipped: 0,
              results: forums.map((f) => ({
                account_id: accountId,
                fid: f.fid,
                fname: f.fname,
                sign_date_cst: today,
                status: 'success',
                attempts: 1,
                exp_gained: 8,
                error_code: null,
                error_message: null,
                updated_at: today,
              })),
            },
          ],
        }),
      });
    });

    await page.route('**/api/sign/logs*', async (route) => {
      await route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({
          ok: true,
          data: (signCalled ? forums : []).map((f) => ({
            account_id: accountId,
            fid: f.fid,
            fname: f.fname,
            sign_date_cst: today,
            status: 'success',
            attempts: 1,
            exp_gained: 8,
            error_code: null,
            error_message: null,
            updated_at: today,
          })),
        }),
      });
    });

    await page.route('**/api/sign/config/*', async (route) => {
      if (route.request().method() === 'PUT') {
        const patch = route.request().postDataJSON() as Record<string, unknown>;
        savedConfig = { ...savedConfig, ...patch };
      }
      await route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({ ok: true, data: savedConfig }),
      });
    });

    // 重新载入使首页重新请求 sign/summary
    await page.reload();
    await waitForAppReady(page, server.url);

    await page.getByTestId('home-tab-forums').click();
    await expect(page.getByTestId('home-frequent-forums')).toBeVisible();
    const signBtn = page.getByTestId('home-sign-btn');
    await expect(signBtn, '进吧「我关注的贴吧」应展示安静的一键签到按钮').toBeVisible();
    await signBtn.click();

    await expect.poll(() => signCalled).toBe(true);
    const doneBadge = page.getByTestId('home-sign-done');
    await expect(doneBadge, '签到完成后应变为已签完成态徽标').toBeVisible();
    await expect(doneBadge).toContainText(`已签 ${forums.length}/${forums.length}`);

    // 点击完成态徽标打开签到明细弹窗
    await doneBadge.click();
    const modal = page.getByRole('dialog').first();
    await expect(modal).toBeVisible();
    await expect(modal).toContainText(forums[0].fname);
    await auditDomHealth(page, 'r7:sign-detail-modal', { strictExternalImages: false });
    await page.keyboard.press('Escape');
    await expect(modal).toBeHidden();

    // 设置页 -> 账号与签到 -> 定时自动签到配置保存
    await navigateToPage(page, 'settings');
    await openSettingsSection(page, '账号');
    await expect(page.getByText('定时自动签到')).toBeVisible();
    const timeInput = page.locator('#sign-time-cst');
    await expect(timeInput).toBeVisible();
    await timeInput.fill('09:30');
    await timeInput.locator('..').getByRole('button', { name: '保存', exact: true }).click();
    await expect.poll(() => savedConfig.daily_hour_cst).toBe(9);
    await expect.poll(() => savedConfig.daily_minute_cst).toBe(30);
    await expect(page.getByText('自动签到设置已保存')).toBeVisible();
    await auditDomHealth(page, 'r7:sign-settings', { strictExternalImages: false });

    health.assertClean('R7-PKG1');
    } finally {
      await server.stop();
    }
  });

  test('R7-PKG2: 大吧主加精/置顶、更多管理（回收站/黑名单跨吧同步/工作量统计导出）与清理用户历史', async ({ page }) => {
    const health = attachHealthTracker(page);
    await waitForAppReady(page);
    const forums = await readFixtureForums(page);
    const managedForum = forums.find((f) => f.bawu_role !== 'none') ?? forums[0];
    const extraTargetFid = forums.find((f) => f.fid !== managedForum.fid)?.fid ?? 990002;
    const extraTargetFname = forums.find((f) => f.fid !== managedForum.fid)?.fname ?? '备份测试吧';

    // 将目标吧在测试响应中提升为大吧主，并补齐第二个管辖吧以验收跨吧同步预览
    await page.route('**/api/forums', async (route) => {
      if (route.request().method() !== 'GET') {
        await route.continue();
        return;
      }
      const res = await route.fetch();
      const env = (await res.json()) as { data?: Array<Record<string, unknown>> };
      const list = (env.data ?? []).map((f) =>
        Number(f.fid) === managedForum.fid
          ? { ...f, bawu_role: 'admin' }
          : Number(f.fid) === extraTargetFid
            ? { ...f, bawu_role: 'manager' }
            : f,
      );
      if (!list.some((f) => Number(f.fid) === extraTargetFid)) {
        list.push({
          fid: extraTargetFid,
          fname: extraTargetFname,
          avatar_url: '',
          member_num: 1200,
          thread_num: 500,
          bawu_role: 'manager',
          patrol_enabled: false,
          is_pinned: false,
          managed_by_account_id: null,
        });
      }
      await route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ ok: true, data: list }) });
    });

    let goodCalled = false;
    let topCalled = false;
    let recoverCalled = false;
    let syncPreviewCalled = false;
    let statsExportedFormat = '';
    let purgePreviewCalled = false;
    let purgeExecuteCalled = false;

    await page.route(`**/api/forums/${managedForum.fid}/threads/*/good`, async (route) => {
      goodCalled = true;
      await route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ ok: true, data: { ok: true } }) });
    });
    await page.route(`**/api/forums/${managedForum.fid}/threads/*/top`, async (route) => {
      topCalled = true;
      await route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ ok: true, data: { ok: true } }) });
    });
    await page.route(`**/api/forums/${managedForum.fid}/recycle-bin/recover`, async (route) => {
      recoverCalled = true;
      await route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({
          ok: true,
          data: {
            results: [{ tid: 88101, pid: 0, ok: true, message: null }],
            succeeded: 1,
            failed: 0,
          },
        }),
      });
    });
    await page.route(`**/api/forums/${managedForum.fid}/recycle-bin*`, async (route) => {
      if (route.request().url().includes('/recover')) {
        await route.fallback();
        return;
      }
      await route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({
          ok: true,
          data: {
            items: [
              {
                tid: 88101,
                pid: 0,
                is_thread: true,
                title: '误删的科普分享帖',
                content: '这是一篇被系统误吞的正常科普帖子。',
                author_name: '科普君',
                operator: '系统',
                deleted_at: Math.floor(Date.now() / 1000) - 3600,
              },
            ],
            has_more: false,
            page: 1,
          },
        }),
      });
    });
    await page.route(`**/api/forums/${managedForum.fid}/blacklist*`, async (route) => {
      await route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({
          ok: true,
          data: {
            items: [
              { user_id: 10001, portrait: 'tb.1.demo_black', user_name: 'demo_b', nick_name: '黑名单样本' },
            ],
            has_more: false,
            page: 1,
          },
        }),
      });
    });
    await page.route('**/api/blacklist/sync/preview', async (route) => {
      syncPreviewCalled = true;
      await route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({
          ok: true,
          data: {
            source_fid: managedForum.fid,
            targets: [
              {
                target_fid: extraTargetFid,
                target_fname: extraTargetFname,
                to_add: [{ user_id: 10001, portrait: 'tb.1.demo_black', user_name: 'demo_b', nick_name: '黑名单样本' }],
                skipped_existing: 0,
              },
            ],
          },
        }),
      });
    });
    await page.route(`**/api/forums/${managedForum.fid}/bawu-stats/export*`, async (route) => {
      statsExportedFormat = new URL(route.request().url()).searchParams.get('format') ?? '';
      await route.fulfill({
        status: 200,
        contentType: statsExportedFormat === 'json' ? 'application/json' : 'text/csv; charset=utf-8',
        body: statsExportedFormat === 'json'
          ? '{"operators":[]}'
          : '操作人,删帖,封禁,恢复,加精置顶,其他,合计\n示例吧务,5,2,1,3,0,11\n',
      });
    });
    await page.route(`**/api/forums/${managedForum.fid}/bawu-stats?*`, async (route) => {
      await route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({
          ok: true,
          data: {
            fid: managedForum.fid,
            fname: managedForum.fname,
            sampled_post_logs: 12,
            sampled_user_logs: 4,
            operators: [
              {
                operator: '示例吧务',
                post_deletes: 5,
                user_bans: 2,
                recovers: 1,
                goods_and_tops: 3,
                other_actions: 0,
                total_actions: 11,
              },
            ],
          },
        }),
      });
    });
    await page.route(`**/api/forums/${managedForum.fid}/purge-user/preview`, async (route) => {
      purgePreviewCalled = true;
      await route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({
          ok: true,
          data: {
            plan_id: 'purge-plan-r7',
            fid: managedForum.fid,
            fname: managedForum.fname,
            portrait: 'tb.1.target_demo',
            threads_count: 1,
            posts_count: 2,
            exempt_count: 0,
            exempt_reason: null,
            sample_items: [
              { tid: 1001, pid: 0, is_thread: true, title: '违规宣传贴样本', snippet: '违规宣传' },
              { tid: 1002, pid: 2002, is_thread: false, title: '', snippet: '连续刷屏回复样本' },
            ],
          },
        }),
      });
    });
    await page.route(`**/api/forums/${managedForum.fid}/purge-user/execute`, async (route) => {
      purgeExecuteCalled = true;
      await route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({
          ok: true,
          data: {
            plan_id: 'purge-plan-r7',
            kind: 'purge_user',
            status: 'completed',
            total: 3,
            succeeded: 3,
            failed: 0,
            skipped: 0,
            message: null,
          },
        }),
      });
    });

    await page.reload();
    await waitForAppReady(page);

    // 1. 打开帖子详情测试大吧主加精 & 置顶
    await openForum(page, managedForum.fname);
    await openThread(page);
    const threadMore = page.locator(SELECTORS.activeMain).getByRole('button', { name: '更多操作' }).first();
    await threadMore.click();
    await page.getByRole('menuitem', { name: /设为精华|取消加精/ }).first().click();
    await expect.poll(() => goodCalled).toBe(true);

    await threadMore.click();
    await page.getByRole('menuitem', { name: /设为置顶|取消置顶/ }).first().click();
    await expect.poll(() => topCalled).toBe(true);

    // 2. 返回贴吧进入「更多管理」验证回收站恢复、黑名单跨吧同步预览、工作量统计与导出
    await openForum(page, managedForum.fname);
    const forumMain = page.locator(SELECTORS.activeMain).first();
    await forumMain.getByRole('radio', { name: '更多管理', exact: true }).click();

    await expect(forumMain.getByText('误删的科普分享帖')).toBeVisible();
    await forumMain.locator('input[type="checkbox"]').first().check();
    await forumMain.getByRole('button', { name: /批量恢复 \(1\)/ }).click();
    const recoverConfirm = page.getByRole('dialog').last();
    await expect(recoverConfirm).toBeVisible();
    await recoverConfirm.getByRole('button', { name: '确认恢复', exact: true }).click();
    await expect.poll(() => recoverCalled).toBe(true);
    await expect(forumMain.getByText('已恢复')).toBeVisible();

    // 黑名单 & 跨吧同步预览
    await forumMain.getByRole('radio', { name: '本吧黑名单', exact: true }).click();
    await expect(forumMain.getByText('黑名单样本')).toBeVisible();
    const syncCheckbox = forumMain.locator('label', { hasText: extraTargetFname }).locator('input[type="checkbox"]');
    await syncCheckbox.check();
    await forumMain.getByRole('button', { name: '预览同步差异' }).click();
    await expect.poll(() => syncPreviewCalled).toBe(true);
    await expect(forumMain.getByText('新增 1 条')).toBeVisible();

    // 吧务工作量统计与导出
    await forumMain.getByRole('radio', { name: '工作量统计', exact: true }).click();
    await expect(forumMain.getByText('示例吧务')).toBeVisible();
    await forumMain.getByRole('button', { name: '导出表格' }).first().click();
    await expect.poll(() => statsExportedFormat).toBe('csv');
    await auditDomHealth(page, 'r7:forum-more-admin', { strictExternalImages: false });

    // 3. 个人档案「管理 / 封禁」→「清理 TA 在本吧的发言历史…」两步流
    await openProfileBySearch(page, FIXTURE_USER_NAME);
    const modSection = page.locator('aside', { hasText: '个人档案' }).last();
    await expect(modSection).toBeVisible();
    const moderateTab = modSection.getByRole('radio', { name: /管理\s*\/\s*封禁/ });
    if ((await moderateTab.count()) > 0) {
      await moderateTab.first().click();
    }
    const manageToggle = modSection.getByRole('button', { name: /管理\s*\/\s*封禁/ });
    if ((await manageToggle.count()) > 0 && (await modSection.getByRole('button', { name: /在 \d+ 个吧封禁|先选择贴吧/ }).count()) === 0) {
      await manageToggle.first().click();
    }
    await expect(modSection.getByRole('button', { name: /在 \d+ 个吧封禁|先选择贴吧/ }).or(modSection.locator('li input[type="checkbox"]').first()).first()).toBeVisible();
    const forumCheckboxes = modSection.locator('li input[type="checkbox"]');
    const cbCount = await forumCheckboxes.count();
    for (let i = 0; i < cbCount; i += 1) {
      const cb = forumCheckboxes.nth(i);
      const labelText = (await cb.locator('..').innerText()).trim();
      if (labelText.includes(managedForum.fname)) {
        if (!(await cb.isChecked())) await cb.check();
      } else if (await cb.isChecked()) {
        await cb.uncheck();
      }
    }
    const purgeBtn = modSection.getByTestId('moderate-purge-history-btn');
    await expect(purgeBtn).toBeVisible();
    await purgeBtn.click();
    await expect.poll(() => purgePreviewCalled).toBe(true);
    const purgeDialog = page.getByRole('dialog').last();
    await expect(purgeDialog).toContainText('违规宣传贴样本');
    await purgeDialog.getByRole('button', { name: '确认清理', exact: true }).click();
    // 确认对话框二次确认
    const confirmDialog = page.getByRole('dialog').last();
    await confirmDialog.getByRole('button', { name: '确认清理', exact: true }).click();
    await expect.poll(() => purgeExecuteCalled).toBe(true);
    await auditDomHealth(page, 'r7:purge-user-modal', { strictExternalImages: false });

    health.assertClean('R7-PKG2');
  });

  test('R7-PKG345: 帖子导出(MD/HTML/JSON)、帖内检索、收藏足迹、Ctrl+K三态搜帖、一键不再看TA+撤销、规则防挖坟/连楼与账号整理', async ({ page }) => {
    const health = attachHealthTracker(page);
    page.on('response', (res) => {
      if (res.status() >= 400) {
        console.log(`[r7:http-${res.status()}] ${res.request().method()} ${res.url()}`);
      }
    });
    await waitForAppReady(page);
    const forums = await readFixtureForums(page);
    const managedForum = forums.find((f) => f.bawu_role !== 'none') ?? forums[0];
    const exportFormats: string[] = [];
    let mutedCalled = false;
    let unfollowPreviewCalled = false;
    let unfollowExecCalled = false;
    let selfScanCalled = false;

    await page.route('**/api/threads/*/export*', async (route) => {
      const payload = (route.request().postDataJSON() ?? {}) as { format?: string };
      const fmt = payload.format ?? new URL(route.request().url()).searchParams.get('format') ?? 'markdown';
      exportFormats.push(fmt);
      await route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({
          ok: true,
          data: {
            filename: `thread-export.${fmt === 'markdown' ? 'md' : fmt}`,
            content_type: fmt === 'html' ? 'text/html' : fmt === 'json' ? 'application/json' : 'text/markdown',
            content: fmt === 'json' ? '{"title":"demo"}' : '# demo',
            pages_fetched: 1,
            posts_count: 3,
            inlined_images: 0,
            degraded_images: 0,
            warnings: [],
          },
        }),
      });
    });
    await page.route('**/api/browse/quick-mute', async (route) => {
      mutedCalled = true;
      await route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({
          ok: true,
          data: { rule_preset_id: 'preset-mute-r7', value: 'tb.1.muted', added: true },
        }),
      });
    });
    await page.route('**/api/search/threads*', async (route) => {
      await route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({
          ok: true,
          data: {
            items: [
              {
                tid: 77001,
                fid: managedForum.fid,
                fname: managedForum.fname,
                title: '三态搜帖命中结果样本',
                snippet: '关键词命中内容摘要',
                author_name: '作者样本',
                reply_num: 12,
                last_time: Math.floor(Date.now() / 1000) - 600,
              },
            ],
            has_more: false,
            page: 1,
          },
        }),
      });
    });
    await page.route('**/api/accounts/*/unfollow/preview', async (route) => {
      unfollowPreviewCalled = true;
      await route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({
          ok: true,
          data: {
            plan_id: 'unfollow-plan-r7',
            eligible_count: 1,
            excluded_count: 1,
            items: [
              { fid: managedForum.fid, fname: managedForum.fname, member_num: 9000, exempt_reason: '担任吧务，已自动保护' },
              { fid: 998877, fname: '闲置旧吧', member_num: 120, exempt_reason: null },
            ],
          },
        }),
      });
    });
    await page.route('**/api/accounts/*/unfollow/execute', async (route) => {
      unfollowExecCalled = true;
      await route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({
          ok: true,
          data: {
            plan_id: 'unfollow-plan-r7',
            kind: 'unfollow',
            status: 'completed',
            total: 1,
            succeeded: 1,
            failed: 0,
            skipped: 0,
            message: null,
          },
        }),
      });
    });
    await page.route('**/api/accounts/*/self-posts/scan', async (route) => {
      selfScanCalled = true;
      await route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({
          ok: true,
          data: {
            plan_id: 'self-plan-r7',
            threads_count: 1,
            posts_count: 1,
            sample_items: [
              { tid: 55001, pid: 0, is_thread: true, title: '本人历史测试帖', snippet: '测试内容' },
            ],
          },
        }),
      });
    });

    // 1. 帖子导出（MD / HTML / JSON）+ 帖内检索 + 收藏 + 1键不再看TA
    await openForum(page, FIXTURE_FORUM_NAME);
    await openThread(page);
    const activeMain = page.locator(SELECTORS.activeMain).first();

    // 帖内检索
    await pickThreadMenuItem(page, '帖内搜索');
    const inThreadSearch = activeMain.locator('input[type="search"]').first();
    await expect(inThreadSearch).toBeVisible();
    await inThreadSearch.fill('#1');
    await inThreadSearch.press('Enter');

    // 收藏按钮
    const bookmarkBtn = activeMain.getByRole('button', { name: /收藏帖子|取消收藏/ }).first();
    await bookmarkBtn.click();

    // 导出存档弹窗（验证 MD / HTML / JSON 三种格式）
    await pickThreadMenuItem(page, /离线存档 \/ 导出帖子/);
    const exportDialog = page.getByRole('dialog').last();
    await expect(exportDialog).toBeVisible();
    await auditDomHealth(page, 'r7:thread-export-modal', { strictExternalImages: false });
    await exportDialog.getByRole('button', { name: /导出并下载/ }).click();
    await expect.poll(() => exportFormats.includes('markdown')).toBe(true);
    if (await exportDialog.isVisible()) {
      await page.keyboard.press('Escape');
      await expect(exportDialog).toBeHidden();
    }
    for (const [fmt, radioRe] of [
      ['html', /安全单文件网页/],
      ['json', /完整数据备份/],
    ] as const) {
      await pickThreadMenuItem(page, /离线存档 \/ 导出帖子/);
      const d = page.getByRole('dialog').last();
      await expect(d).toBeVisible();
      await d.getByRole('radio', { name: radioRe }).click();
      await d.getByRole('button', { name: /导出并下载/ }).click();
      await expect.poll(() => exportFormats.includes(fmt)).toBe(true);
      if (await d.isVisible()) {
        await page.keyboard.press('Escape');
        await expect(d).toBeHidden();
      }
    }

    // 1键不再看 TA + 撤销 toast
    await activeMain.getByRole('button', { name: '更多操作' }).first().click();
    const muteItem = page.getByRole('menuitem', { name: /不再看 TA/ });
    if ((await muteItem.count()) > 0) {
      await muteItem.first().click();
      await expect.poll(() => mutedCalled).toBe(true);
      await expect(page.getByRole('button', { name: '撤销' })).toBeVisible();
    } else {
      await page.keyboard.press('Escape');
    }

    // 2. Ctrl+K 三态搜帖
    await page.keyboard.press('Control+k');
    const palette = page.getByRole('dialog').last();
    await expect(palette).toBeVisible();
    await palette.getByRole('button', { name: '全站搜帖' }).click();
    await palette.locator('input').first().fill('样本');
    await expect(palette.getByText('三态搜帖命中结果样本')).toBeVisible();
    await auditDomHealth(page, 'r7:palette-global-search', { strictExternalImages: false });
    await page.keyboard.press('Escape');

    // 3. 规则编辑器防挖坟 & 连楼刷屏字段
    await navigateToPage(page, 'rules');
    const newRuleBtn = page.getByRole('button', { name: /新建/ }).first();
    if ((await newRuleBtn.count()) > 0) {
      await newRuleBtn.click();
    }
    await expect(page.getByLabel('防挖坟静默天数')).toBeVisible();
    await expect(page.getByLabel('连楼统计时间窗口秒数')).toBeVisible();
    await expect(page.getByLabel('连楼次数上限')).toBeVisible();
    await auditDomHealth(page, 'r7:rules-r7-fields', { strictExternalImages: false });

    // 4. 设置页「账号整理」批量取关 & 清理自己历史两步流
    await navigateToPage(page, 'settings');
    await openSettingsSection(page, '账号');
    await page.getByTestId('accounts-cleanup-btn').click();
    const cleanupDialog = page.getByRole('dialog').last();
    await expect(cleanupDialog).toBeVisible();
    await cleanupDialog.getByRole('button', { name: '预扫关注列表' }).click();
    await expect.poll(() => unfollowPreviewCalled).toBe(true);
    await expect(cleanupDialog.getByText('闲置旧吧')).toBeVisible();
    await cleanupDialog.locator('label, li', { hasText: '闲置旧吧' }).locator('input[type="checkbox"]').first().check();
    await cleanupDialog.getByRole('button', { name: /确认取关 \(1\)/ }).click();
    await page.getByRole('dialog').last().getByRole('button', { name: /确认取关/ }).click();
    await expect.poll(() => unfollowExecCalled).toBe(true);

    // 切换到「清理我的历史发言」
    await cleanupDialog.getByRole('radio', { name: '清理我的历史发言' }).click();
    await cleanupDialog.getByRole('button', { name: /扫描|重新扫描|预扫/ }).first().click();
    await expect.poll(() => selfScanCalled).toBe(true);
    await expect(cleanupDialog.getByText('本人历史测试帖')).toBeVisible();
    await auditDomHealth(page, 'r7:account-cleanup-modal', { strictExternalImages: false });
    await page.keyboard.press('Escape');

    // 5. 账号菜单 → 我的收藏（含离线存档）与浏览历史
    await page.locator(SELECTORS.accountMenuBtn).click();
    await page.locator('[role="menu"]').first().getByRole('menuitem', { name: '我的收藏' }).click();
    const bookmarksMain = page.locator('main[aria-label="我的收藏"]');
    await expect(bookmarksMain).toBeVisible();
    await bookmarksMain.getByRole('radio', { name: /离线存档/ }).click();
    await expect(bookmarksMain.getByPlaceholder(/筛选本地已存档/)).toBeVisible();
    await auditDomHealth(page, 'r7:bookmarks-archives', { strictExternalImages: false });
    await page.locator(SELECTORS.accountMenuBtn).click();
    await page.locator('[role="menu"]').first().getByRole('menuitem', { name: '浏览历史' }).click();
    await expect(page.locator('main[aria-label="浏览历史"]')).toBeVisible();

    health.assertClean('R7-PKG345');
  });

  test('R7-INPUT-B: 设置页阅读习惯与连接区域渲染正常且零禁用词', async ({ page }) => {
    const health = attachHealthTracker(page);
    await waitForAppReady(page);
    await navigateToPage(page, 'settings');
    await openSettingsSection(page, '外观与连接');
    await expect(page.locator(SELECTORS.activeMain).first()).toContainText('连接');
    await auditDomHealth(page, 'r7:settings-connection', { strictExternalImages: false });
    health.assertClean('R7-INPUT-B');
  });
});

test.describe('R7-INPUT-G: 移动端默认「网页登录」与桌面端默认扫码', () => {
  let server: FreshServerHandle;

  test.beforeAll(async () => {
    server = await startFreshServer({ seedEmpty: true });
  });

  test.afterAll(async () => {
    await server?.stop();
  });

  test('桌面环境 LoginDialog 默认选中扫码', async ({ page }) => {
    const health = attachHealthTracker(page);
    await page.goto(server.url);
    await page.getByTestId('home-tab-forums').click();
    await expect(page.getByTestId('home-onboarding-card')).toBeVisible();
    await page.getByTestId('home-login-btn').click();
    const modal = page.getByTestId('login-modal');
    await expect(modal).toBeVisible();
    await expect(modal.getByTestId('login-tab-qr')).toHaveAttribute('aria-selected', 'true');
    const firstTab = modal.getByRole('tab').first();
    await expect(firstTab).toContainText('扫码登录');
    await page.keyboard.press('Escape');
    health.assertClean('R7-INPUT-G-desktop');
  });

  test('移动端模拟环境 LoginDialog 默认选中首位「网页登录」，切到扫码显示辅助说明与保存二维码', async ({ page }) => {
    const health = attachHealthTracker(page);
    await page.addInitScript((baseUrl: string) => {
      const wsUrl = baseUrl.replace(/^http/, 'ws');
      (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {
        invoke: async (cmd: string) => {
          if (cmd === 'get_local_server_info') {
            return {
              base_url: baseUrl,
              ws_url: wsUrl,
              local_token: null,
              version: '0.1.0',
              running: true,
            };
          }
          if (cmd === 'save_qr_image') {
            return { saved: true };
          }
          return null;
        },
      };
    }, server.url);

    await page.route('**/api/auth/qr/start', async (route) => {
      await route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({
          ok: true,
          data: {
            sign: 'r7-mobile-qr-sign',
            qr_url: 'data:image/svg+xml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHdpZHRoPSIxODAiIGhlaWdodD0iMTgwIj48cmVjdCB3aWR0aD0iMTgwIiBoZWlnaHQ9IjE4MCIgZmlsbD0iI2ZmZiIvPjx0ZXh0IHg9IjMwIiB5PSI5NSIgZmlsbD0iIzExMSI+UVIgVEVTVDwvdGV4dD48L3N2Zz4=',
            status: 'pending',
            message: null,
          },
        }),
      });
    });

    await page.setViewportSize({ width: 390, height: 844 });
    await page.goto(server.url);
    await page.getByTestId('nav-item-forums').click();
    await expect(page.getByTestId('home-onboarding-card')).toBeVisible();
    await page.getByTestId('home-login-btn').click();

    const modal = page.getByTestId('login-modal');
    await expect(modal).toBeVisible();
    const firstTab = modal.getByRole('tab').first();
    await expect(firstTab).toContainText('网页登录');
    await expect(modal.getByTestId('login-tab-web')).toHaveAttribute('aria-selected', 'true');
    await auditDomHealth(page, 'r7:mobile-login-web-default', { strictExternalImages: false });

    // 切换到扫码登录标签
    await modal.getByTestId('login-tab-qr').click();
    await expect(modal.getByTestId('qr-status')).toContainText('可用另一台设备扫码');
    await expect(modal.getByTestId('qr-save-btn')).toBeVisible();
    await expect(modal.getByTestId('qr-save-btn')).toContainText('保存二维码');
    await auditDomHealth(page, 'r7:mobile-login-qr-helper', { strictExternalImages: false });

    health.assertClean('R7-INPUT-G-mobile');
  });
});
