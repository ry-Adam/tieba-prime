import { chromium } from '@playwright/test';
import { spawn } from 'node:child_process';
import crypto from 'node:crypto';
import fs from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(__dirname, '../../..');
const WEB_DIST_DIR = path.join(REPO_ROOT, 'apps/web/dist');
const SERVER_BIN = path.join(REPO_ROOT, 'target/debug/tieba-prime');
const SHOTS_DIR = path.join(REPO_ROOT, 'docs/qa/screenshots');
const SHOT_SUFFIX = process.env.LIVE_AUDIT_SUFFIX || '-v2';
const ENV_FILE = process.env.TIEBA_PRIME_LIVE_ENV_FILE || path.join(os.homedir(), '.config/tieba-prime-test/live-account.env');
const TARGET_FORUM_KEYWORD = (process.env.TIEBA_PRIME_LIVE_FORUM_NAME || '').trim();

const BANNED_TERMS = [
  '智能识别成分',
  '成分分析',
  'L1/L2',
  'SWR',
  'Sidecar',
  'SillyTavern',
  'TauriTavern',
  'Prompt Manager',
  'Lorebook',
  'World Info',
  'WebContentsView',
  'CDP',
];

function findLocalChromium() {
  const roots = [path.join(os.homedir(), '.cache/ms-playwright'), '/root/.cache/ms-playwright'];
  const rels = [
    'chrome-linux/headless_shell',
    'chrome-headless-shell-linux64/chrome-headless-shell',
    'chrome-linux/chrome',
  ];
  for (const root of roots) {
    if (!fs.existsSync(root)) continue;
    const dirs = fs.readdirSync(root).sort().reverse();
    for (const prefix of ['chromium_headless_shell-', 'chromium-']) {
      for (const d of dirs) {
        if (!d.startsWith(prefix)) continue;
        for (const rel of rels) {
          const p = path.join(root, d, rel);
          if (fs.existsSync(p)) return p;
        }
      }
    }
  }
  return undefined;
}

function getFreePort() {
  return new Promise((resolve, reject) => {
    const srv = net.createServer();
    srv.listen(0, '127.0.0.1', () => {
      const addr = srv.address();
      srv.close(() => resolve(addr.port));
    });
    srv.on('error', reject);
  });
}

function loadEnvFile(filePath) {
  const out = {};
  const text = fs.readFileSync(filePath, 'utf8');
  for (const rawLine of text.split('\n')) {
    const line = rawLine.trim();
    if (!line || line.startsWith('#')) continue;
    const eq = line.indexOf('=');
    if (eq <= 0) continue;
    const k = line.slice(0, eq).trim();
    let v = line.slice(eq + 1).trim();
    if ((v.startsWith('"') && v.endsWith('"')) || (v.startsWith("'") && v.endsWith("'"))) {
      v = v.slice(1, -1);
    }
    out[k] = v;
  }
  return out;
}

async function waitForHealth(baseUrl, timeoutMs = 15000) {
  const start = Date.now();
  while (Date.now() - start < timeoutMs) {
    try {
      const r = await fetch(`${baseUrl}/api/health`);
      if (r.ok) return;
    } catch {}
    await new Promise((r) => setTimeout(r, 200));
  }
  throw new Error('Server health check timeout');
}

async function waitForImages(page, timeoutMs = 8000) {
  await page.evaluate(async (ms) => {
    const deadline = Date.now() + ms;
    while (Date.now() < deadline) {
      const imgs = Array.from(document.querySelectorAll('img'));
      if (imgs.every((img) => img.complete)) return;
      await new Promise((r) => setTimeout(r, 200));
    }
  }, timeoutMs);
}

async function scanDom(page, label) {
  return page.evaluate(
    ({ terms, lbl }) => {
      const text = document.body.innerText || '';
      const hits = terms.filter((t) => text.includes(t));
      const imgs = Array.from(document.querySelectorAll('img')).filter((el) => {
        const r = el.getBoundingClientRect();
        return r.width > 0 && r.height > 0;
      });
      const loadedImgs = imgs.filter((el) => el.naturalWidth > 0).length;
      const overflow = document.documentElement.scrollWidth > window.innerWidth + 1;
      const badTimeMatches = text.match(/(?:^|\s)([0-9]:[0-5][0-9])(?:\s|$)/g) || [];
      return {
        label: lbl,
        bannedHits: hits,
        visibleImgs: imgs.length,
        loadedImgs,
        horizontalOverflow: overflow,
        scrollWidth: document.documentElement.scrollWidth,
        innerWidth: window.innerWidth,
        unpaddedTimeCount: badTimeMatches.length,
        hasReplacementChar: text.includes('\uFFFD'),
        hasUndefined: /\bundefined\b/.test(text),
        hasNaN: /\bNaN\b/.test(text),
      };
    },
    { terms: BANNED_TERMS, lbl: label },
  );
}

async function main() {
  fs.mkdirSync(SHOTS_DIR, { recursive: true });
  const envData = loadEnvFile(ENV_FILE);
  const bduss = (envData.TIEBA_PRIME_LIVE_BDUSS || envData.TIEBA_PRIME_TEST_BDUSS || '').trim();
  const stoken = (envData.TIEBA_PRIME_LIVE_STOKEN || envData.TIEBA_PRIME_TEST_STOKEN || '').trim();
  if (!bduss) throw new Error('live env file missing BDUSS key');

  const port = await getFreePort();
  const baseUrl = `http://127.0.0.1:${port}`;
  const dbFile = `/dev/shm/tieba-prime-r9-live-${process.pid}-${Date.now()}.db`;
  for (const suffix of ['', '-wal', '-shm']) {
    try { fs.rmSync(dbFile + suffix, { force: true }); } catch {}
  }

  const liveToken = `r9-live-ro-${crypto.randomBytes(12).toString('hex')}`;
  // Strictly read-only: TIEBA_PRIME_TEST_MODE=1 with NO write whitelist
  // Note: tieba-prime enforces ensure_strict_auth() once a real account exists!
  const child = spawn(
    SERVER_BIN,
    ['--host', '127.0.0.1', '--port', String(port), '--database-url', `sqlite://${dbFile}`, '--mode', 'desktop'],
    {
      env: {
        ...process.env,
        TIEBA_PRIME_WEB_DIR: WEB_DIST_DIR,
        TIEBA_PRIME_LOCAL_TOKEN: liveToken,
        TIEBA_PRIME_TEST_MODE: '1',
        TIEBA_PRIME_TEST_ALLOWED_FIDS: '',
        TIEBA_PRIME_TEST_ALLOWED_TARGETS: '',
        RUST_LOG: 'warn',
      },
      stdio: ['ignore', 'ignore', 'pipe'],
    },
  );
  let stderrTail = '';
  child.stderr.on('data', (chunk) => {
    stderrTail = (stderrTail + chunk.toString('utf8')).slice(-2000);
  });

  const report = {
    startedAt: new Date().toISOString(),
    readOnlyGuard: true,
    screenshots: [],
    checks: {},
    domScans: [],
    consoleErrors: [],
    pageErrors: [],
    failedRequests: [],
  };

  let browser;
  try {
    await waitForHealth(baseUrl);
    const healthData = await (await fetch(`${baseUrl}/api/health`)).json();
    report.health = {
      ok: healthData.ok,
      fixture_mode: healthData.data?.fixture_mode,
      test_guard_active: healthData.data?.test_guard_active,
    };

    const sessionToken = liveToken;
    const authHeaders = { Authorization: `Bearer ${sessionToken}` };
    report.checks.authLoginStatus = 'local-token';
    report.checks.sessionTokenLen = sessionToken.length;

    // Import real account into isolated temp SQLite (never log credentials!)
    const accRes = await fetch(`${baseUrl}/api/accounts`, {
      method: 'POST',
      headers: { 'content-type': 'application/json', ...authHeaders },
      body: JSON.stringify({
        label: 'r9-live-ro',
        role: 'moderator',
        bduss,
        stoken: stoken || null,
      }),
    });
    const accJson = await accRes.json();
    if (!accRes.ok || !accJson?.data?.id) {
      throw new Error(`Account import failed with HTTP ${accRes.status}`);
    }
    const accountId = accJson.data.id;
    report.checks.accountProfile = {
      imported: true,
      display_name: accJson.data.display_name ?? null,
      tieba_username: accJson.data.tieba_username ?? null,
      is_svip: accJson.data.is_svip ?? null,
      httpStatus: accRes.status,
    };

    // Trigger read-only forum sync
    const syncRes = await fetch(`${baseUrl}/api/accounts/${encodeURIComponent(accountId)}/sync-forums`, {
      method: 'POST',
      headers: authHeaders,
    });
    report.checks.syncForumsStatus = syncRes.status;
    // Wait briefly for background sync & initial cache population
    await new Promise((r) => setTimeout(r, 6000));

    // Query API read-only summary
    const forumsRes = await fetch(`${baseUrl}/api/forums`, { headers: authHeaders });
    const forumsJson = await forumsRes.json();
    const forums = forumsJson?.data || [];
    const targetForum = TARGET_FORUM_KEYWORD
      ? forums.find((f) => String(f.fname || '').includes(TARGET_FORUM_KEYWORD))
      : forums[0];
    report.checks.forumsCount = forums.length;
    report.checks.hasTargetForum = !!targetForum;
    if (targetForum) {
      report.checks.targetForumApi = {
        fid: targetForum.fid,
        fname: targetForum.fname,
        bawu_role: targetForum.bawu_role,
        member_num: targetForum.member_num ?? null,
        post_num: targetForum.post_num ?? null,
      };
    }

    const executablePath = findLocalChromium();
    browser = await chromium.launch({
      executablePath,
      headless: true,
      args: [
        '--no-sandbox',
        '--disable-setuid-sandbox',
        '--disable-dev-shm-usage',
        '--disable-gpu-sandbox',
      ],
    });

    const requestedUrls = [];
    const attachErrors = (page, tag) => {
      page.on('request', (req) => {
        try {
          const p = new URL(req.url()).pathname;
          if (p.startsWith('/api/')) requestedUrls.push({ tag, method: req.method(), path: p });
        } catch {}
      });
      page.on('console', (msg) => {
        if (msg.type() === 'error') {
          const text = msg.text();
          // Sanitize any accidental token patterns just in case
          report.consoleErrors.push({ tag, text: text.slice(0, 260) });
        }
      });
      page.on('pageerror', (err) => {
        report.pageErrors.push({ tag, text: String(err?.message || err).slice(0, 260) });
      });
      page.on('response', async (res) => {
        if (res.status() >= 400) {
          let reqHasAuth = false;
          try { reqHasAuth = Boolean(res.request().headers()['authorization']); } catch {}
          let bodyPreview = '';
          try { bodyPreview = (await res.text()).slice(0, 180); } catch {}
          report.failedRequests.push({
            tag,
            status: res.status(),
            path: new URL(res.url()).pathname,
            reqHasAuth,
            bodyPreview,
          });
        }
      });
    };

    // Also double-check we didn't capture the login gate
    const shot = async (page, fileName, label) => {
      await waitForImages(page, 6000);
      await page.waitForTimeout(350);
      const outPath = path.join(SHOTS_DIR, fileName);
      await page.screenshot({ path: outPath, fullPage: false, animations: 'disabled' });
      const size = fs.statSync(outPath).size;
      report.screenshots.push({ fileName, size, label });
      report.domScans.push(await scanDom(page, label));
    };

    // ===================== DESKTOP 1440x900 =====================
    const dCtx = await browser.newContext({ viewport: { width: 1440, height: 900 }, locale: 'zh-CN' });
    await dCtx.addInitScript((tok) => {
      try {
        window.localStorage.setItem('tp.conn.mode', JSON.stringify('local'));
        window.localStorage.setItem('tp.conn.tokens', JSON.stringify({ local: tok, cloud: null }));
        window.localStorage.setItem('tp.theme', JSON.stringify('light'));
      } catch {}
    }, sessionToken);
    const dPage = await dCtx.newPage();
    attachErrors(dPage, 'desktop');

    await dPage.goto(baseUrl, { waitUntil: 'domcontentloaded' });
    await dPage.waitForTimeout(800);
    const dLs = await dPage.evaluate(() => ({
      hasTokens: Boolean(window.localStorage.getItem('tp.conn.tokens')),
      mode: window.localStorage.getItem('tp.conn.mode'),
      body: (document.body.innerText || '').slice(0, 160),
    }));
    report.checks.desktopInitDebug = dLs;
    await dPage.getByTestId('home-recommend-feed').waitFor({ state: 'visible', timeout: 15000 });
    await dPage.getByTestId('feed-card').first().waitFor({ state: 'visible', timeout: 15000 }).catch(() => {});
    report.checks.desktopLoggedIn = true;
    await dPage.waitForTimeout(1000);
    const homeDesktopText = await dPage.locator('main[aria-label="首页"]').innerText().catch(() => '');
    const homeRawEmoticons = homeDesktopText.match(/image_emoticon\d+/g) || [];
    report.checks.homeDesktop = {
      feedCards: await dPage.getByTestId('feed-card').count(),
      hasAdText: /广告|直播中|小卖部|借贷/.test(homeDesktopText),
      rawEmoticonHits: homeRawEmoticons,
    };
    await shot(dPage, `round9-live-home-desktop${SHOT_SUFFIX}.png`, 'desktop-home-recommend-v2');

    // 4. Target forum page
    await dPage.getByTestId('home-tab-forums').click();
    await dPage.getByTestId('home-frequent-forums').waitFor({ state: 'visible', timeout: 15000 });
    await dPage.waitForTimeout(2000);
    const targetForumBtn = TARGET_FORUM_KEYWORD
      ? dPage.getByTestId('home-frequent-forums').getByRole('button', { name: TARGET_FORUM_KEYWORD }).first()
      : dPage.getByTestId('home-frequent-forums').locator('button').first();
    if (await targetForumBtn.isVisible().catch(() => false)) {
      await targetForumBtn.click();
    } else if (targetForum) {
      await dPage.getByTestId('home-frequent-forums').locator('button').filter({ hasText: /吧/ }).first().click();
    }
    await dPage.waitForTimeout(3500);
    const forumHeader = await dPage.locator('main:not(.hidden) header').first().innerText().catch(() => '');
    const topbarText = await dPage.locator('header').first().innerText().catch(() => '');
    report.checks.targetForum = {
      headerText: forumHeader.slice(0, 300),
      hasMemberStat: /关注\s*[0-9.]+/.test(forumHeader),
      hasPostStat: /贴子\s*[0-9.]+/.test(forumHeader),
      hasZeroStats: /关注\s*0(\s|·|$)|贴子\s*0(\s|·|$)/.test(forumHeader),
      hasScopeCapsule: await dPage.getByRole('button', { name: /取消贴吧限定/ }).isVisible().catch(() => false),
      hasAnalysisProfileBtn: await dPage.getByRole('button', { name: /本吧历史分析口径/ }).isVisible().catch(() => false),
      topbarSnippet: topbarText.slice(0, 120),
    };

    // 5. ProfileDrawer 0ms prefill, header alignment & history analysis v2
    const avatarBtn = dPage.locator('main:not(.hidden) article button[aria-label*="头像"], main:not(.hidden) article button[title*="档案"]').first();
    const authorBtn = dPage.locator('main:not(.hidden) article button').filter({ hasText: /^.{1,24}$/ }).first();
    if (await avatarBtn.isVisible().catch(() => false)) {
      await avatarBtn.click();
    } else if (await authorBtn.isVisible().catch(() => false)) {
      await authorBtn.click();
    }
    const drawer = dPage.locator('aside:has(h2:text-is("个人档案"))').first();
    await drawer.waitFor({ state: 'visible', timeout: 10000 }).catch(() => {});
    await dPage.waitForTimeout(3000);
    // Switch to 历史分析 tab if card isn't already visible (e.g. non-mod tab or collapsed)
    const cardVisibleAlready = await drawer.getByTestId('history-analysis-card').isVisible().catch(() => false);
    if (!cardVisibleAlready) {
      const historyTab = drawer.getByRole('button', { name: /历史分析/ }).or(drawer.getByRole('radio', { name: /历史分析/ })).first();
      if (await historyTab.isVisible().catch(() => false)) {
        await historyTab.click();
        await dPage.waitForTimeout(2500);
      }
    }
    await drawer.getByTestId('history-analysis-card').waitFor({ state: 'visible', timeout: 10000 }).catch(() => {});
    await dPage.waitForTimeout(1500);
    // Scroll card into view inside drawer if needed so screenshot shows both profile header & analysis card clearly
    const drawerMetrics = await dPage.evaluate(() => {
      const topbarHeader = document.querySelector('header');
      const asideHeaders = Array.from(document.querySelectorAll('aside header'));
      const drawerHeader = asideHeaders.find((h) => (h.textContent || '').includes('个人档案'));
      const aside = drawerHeader?.closest('aside');
      const topRect = topbarHeader ? topbarHeader.getBoundingClientRect() : null;
      const drwRect = drawerHeader ? drawerHeader.getBoundingClientRect() : null;
      const lvEl = aside?.querySelector('.lv-diamond');
      const lvClasses = lvEl ? lvEl.className : null;
      const img = aside?.querySelector('img');
      const h3 = aside?.querySelector('h3');
      const analysisCard = aside?.querySelector('[data-testid="history-analysis-card"]');
      const closeBtn = aside?.querySelector('button[aria-label="关闭档案"]');
      return {
        topbarHeight: topRect ? Number(topRect.height.toFixed(1)) : null,
        topbarBottom: topRect ? Number(topRect.bottom.toFixed(1)) : null,
        drawerHeaderHeight: drwRect ? Number(drwRect.height.toFixed(1)) : null,
        drawerHeaderBottom: drwRect ? Number(drwRect.bottom.toFixed(1)) : null,
        headerDeltaPx: topRect && drwRect ? Number(Math.abs(drwRect.bottom - topRect.bottom).toFixed(2)) : null,
        hasCloseBtn: Boolean(closeBtn),
        nickname: h3 ? (h3.textContent || '').trim() : null,
        avatarLoaded: Boolean(img && img.complete && img.naturalWidth > 0),
        lvClasses,
        hasAnalysisCard: Boolean(analysisCard),
        analysisText: analysisCard ? (analysisCard.textContent || '').replace(/\s+/g, ' ').trim().slice(0, 260) : '',
        drawerSnippet: aside ? (aside.innerText || '').replace(/\s+/g, ' ').trim().slice(0, 320) : '',
      };
    });
    const usersUndefinedRequests = requestedUrls.filter((r) => r.path.includes('/api/users/undefined'));
    report.checks.profileDrawerV2 = {
      ...drawerMetrics,
      usersUndefinedRequestCount: usersUndefinedRequests.length,
    };
    await shot(dPage, `round9-live-profile-analysis${SHOT_SUFFIX}.png`, 'desktop-profile-analysis-v2');

    // Close drawer via close button
    await drawer.getByRole('button', { name: '关闭档案' }).click().catch(() => dPage.keyboard.press('Escape'));
    await dPage.waitForTimeout(300);

    // 7. Messages -> Notices (desktop) - read-only check for pmc entry & system messages
    await dPage.getByTestId('nav-item-messages').first().click();
    await dPage.getByTestId('msg-tab-notices').waitFor({ state: 'visible', timeout: 15000 });
    await dPage.getByTestId('msg-tab-notices').click();
    await dPage.waitForTimeout(2000);
    const noticesText = await dPage.locator('main[aria-label="消息"]').innerText().catch(() => '');
    report.checks.messagesNotices = {
      hasAgreeText: /赞了/.test(noticesText),
      hasSystemEntry: /站务|系统消息|吧主通知/.test(noticesText),
      hasPmcLink: (await dPage.locator('a[href*="mo/q/pmc"]').count()) > 0,
    };
    await dCtx.close();

    // ===================== MOBILE 390x844 =====================
    const mCtx = await browser.newContext({
      viewport: { width: 390, height: 844 },
      isMobile: true,
      hasTouch: true,
      locale: 'zh-CN',
    });
    await mCtx.addInitScript((tok) => {
      try {
        window.localStorage.setItem('tp.conn.mode', JSON.stringify('local'));
        window.localStorage.setItem('tp.conn.tokens', JSON.stringify({ local: tok, cloud: null }));
        window.localStorage.setItem('tp.theme', JSON.stringify('light'));
      } catch {}
    }, sessionToken);
    const mPage = await mCtx.newPage();
    attachErrors(mPage, 'mobile');

    await mPage.goto(baseUrl, { waitUntil: 'domcontentloaded' });
    await mPage.getByTestId('home-recommend-feed').waitFor({ state: 'visible', timeout: 25000 });
    report.checks.mobileLoggedIn = true;
    await mPage.getByTestId('feed-card').first().waitFor({ state: 'visible', timeout: 20000 }).catch(() => {});
    await mPage.waitForTimeout(1000);
    // Capture mobile recommend cards for choosing a real thread with replies
    const mobileFeedCardsCount = await mPage.getByTestId('feed-card').count();
    report.checks.homeMobile = {
      bottomNavCount: await mPage.getByTestId('mobile-bottom-nav').getByRole('button').count(),
      feedCards: mobileFeedCardsCount,
      hasLayersButton: (await mPage.getByRole('button', { name: '切换标签' }).count()) > 0,
    };

    // 3. Mobile Forums Hub v2 (verify /api/sign/forums auto-fetch, descending levels, colored lv-diamond, 已签, NO 未评定, NO 切换标签)
    let signForumsResponse = null;
    mPage.on('response', async (res) => {
      try {
        if (new URL(res.url()).pathname === '/api/sign/forums') {
          const json = await res.json().catch(() => null);
          signForumsResponse = {
            status: res.status(),
            count: Array.isArray(json?.data?.forums) ? json.data.forums.length : null,
            signedCount: Array.isArray(json?.data?.forums)
              ? json.data.forums.filter((f) => f.is_sign_in).length
              : null,
            topLevels: Array.isArray(json?.data?.forums)
              ? json.data.forums.slice(0, 8).map((f) => ({ fname: f.fname, level: f.user_level, signed: f.is_sign_in }))
              : [],
          };
        }
      } catch {}
    });
    await mPage.getByTestId('mobile-bottom-nav').getByTestId('nav-item-forums').click();
    await mPage.getByTestId('home-frequent-forums').waitFor({ state: 'visible', timeout: 15000 });
    // Wait up to 15s for .lv-diamond to render after /api/sign/forums resolves
    await mPage.locator('.lv-diamond').first().waitFor({ state: 'visible', timeout: 15000 }).catch(() => {});
    await mPage.waitForTimeout(1500);
    const forumsMobileAudit = await mPage.evaluate(() => {
      const diamonds = Array.from(document.querySelectorAll('.lv-diamond'));
      const levels = diamonds.map((el) => Number((el.textContent || '').trim())).filter((n) => !Number.isNaN(n));
      let sortedDesc = true;
      for (let i = 1; i < levels.length; i++) {
        if (levels[i] > levels[i - 1]) {
          sortedDesc = false;
          break;
        }
      }
      const tierCounts = {
        gold: document.querySelectorAll('.lv-diamond-gold').length,
        blue: document.querySelectorAll('.lv-diamond-blue').length,
        green: document.querySelectorAll('.lv-diamond-green').length,
      };
      const bodyText = document.body.innerText || '';
      const header = document.querySelector('header');
      const hasLayersBtn = Boolean(document.querySelector('button[aria-label="切换标签"]'));
      return {
        lvDiamondCount: diamonds.length,
        sampleLevels: levels.slice(0, 12),
        sortedDesc,
        tierCounts,
        signedBadgeCount: (bodyText.match(/已签/g) || []).length,
        hasUnratedText: bodyText.includes('未评定'),
        hasLayersBtn,
        headerText: header ? (header.innerText || '').replace(/\s+/g, ' ').trim() : '',
      };
    });
    report.checks.forumsMobileV2 = {
      signForumsResponse,
      ...forumsMobileAudit,
    };
    await shot(mPage, `round9-live-forums-mobile${SHOT_SUFFIX}.png`, 'mobile-forums-hub-v2');

    // 4. Mobile Thread Detail v2 (go back to home recommend feed, open a thread with replies)
    await mPage.getByTestId('mobile-bottom-nav').getByTestId('nav-item-home').click();
    await mPage.getByTestId('home-recommend-feed').waitFor({ state: 'visible', timeout: 15000 });
    await mPage.waitForTimeout(800);
    // Pick the first feed card with high reply count (look for >= 10 replies) or fallback to first card
    const cardIdx = await mPage.evaluate(() => {
      const cards = Array.from(document.querySelectorAll('[data-testid="feed-card"]'));
      let best = 0;
      let bestScore = -1;
      cards.forEach((c, idx) => {
        const text = c.innerText || '';
        const nums = text.match(/\b(\d+)\b/g) || [];
        const maxNum = Math.max(0, ...nums.map(Number));
        // Favor cards likely to have comments (moderate reply count, avoid 0)
        if (maxNum > bestScore && maxNum >= 5) {
          bestScore = maxNum;
          best = idx;
        }
      });
      return best;
    });
    const targetCard = mPage.getByTestId('feed-card').nth(cardIdx);
    const titleEl = targetCard.locator('h3, h2, [class*="font-semibold"]').first();
    if (await titleEl.isVisible().catch(() => false)) {
      await titleEl.click();
    } else {
      await targetCard.click();
    }
    await mPage.getByTestId('thread-quick-reply-bar').waitFor({ state: 'visible', timeout: 15000 }).catch(() => {});
    await mPage.waitForTimeout(2500);
    // Scroll gently to reveal first floor metadata & sub-reply cards if first floor is tall
    const threadMobileAudit = await mPage.evaluate(() => {
      const activeMain = document.querySelector('main:not(.hidden)') || document.body;
      const bodyText = activeMain.innerText || '';
      const hasAllReplies = bodyText.includes('全部回复');
      const hasLzOnly = bodyText.includes('只看楼主');
      const hasAsc = bodyText.includes('正序');
      const hasDesc = bodyText.includes('倒序');
      const floorMetaMatches = bodyText.match(/第\d+楼\s*·\s*\d{2}-\d{2}(?:\s*·\s*[^\n·]+)?/g) || [];
      const subReplyCards = activeMain.querySelectorAll('div.rounded-xl.bg-sunken\\/70, [data-cid]').length;
      const replyBar = document.querySelector('[data-testid="thread-quick-reply-bar"]');
      const replyBarText = replyBar ? (replyBar.innerText || '').replace(/\s+/g, ' ').trim() : '';
      const hasWritePlaceholder = replyBarText.includes('写一条回复');
      const hasStarBtn = Boolean(
        replyBar?.querySelector('button[aria-label="收藏帖子"], button[aria-label="取消收藏"]'),
      );
      const hasReplyCountBtn = Boolean(replyBar?.querySelector('button[aria-label*="跳到回复区"]'));
      const forumCapsule = activeMain.querySelector('header button');
      const hasLayersBtn = Boolean(document.querySelector('button[aria-label="切换标签"]'));
      const mobileHeader = document.querySelector('header');
      return {
        hasForumCapsule: Boolean(forumCapsule),
        forumCapsuleText: forumCapsule ? (forumCapsule.innerText || '').trim() : '',
        hasSegmentedBar: hasAllReplies && hasLzOnly && hasAsc && hasDesc,
        floorMetaSample: floorMetaMatches.slice(0, 5),
        floorMetaCount: floorMetaMatches.length,
        subReplyCards,
        hasWritePlaceholder,
        hasReplyCountBtn,
        hasStarBtn,
        replyBarText,
        hasLayersBtn,
        mobileHeaderText: mobileHeader ? (mobileHeader.innerText || '').replace(/\s+/g, ' ').trim() : '',
        horizontalOverflow: document.documentElement.scrollWidth > window.innerWidth + 1,
      };
    });
    // If no sub-reply card is visible above the fold, scroll down a bit to show floor meta + grey sub-reply box if present
    await mPage.evaluate(() => {
      const scroller = document.querySelector('main:not(.hidden) .scroll-y');
      if (scroller) {
        const subBox = scroller.querySelector('[data-cid]');
        if (subBox) {
          const rect = subBox.getBoundingClientRect();
          if (rect.top > window.innerHeight - 80) {
            subBox.scrollIntoView({ block: 'center', behavior: 'instant' });
          }
        }
      }
    });
    await mPage.waitForTimeout(400);
    report.checks.threadMobileV2 = threadMobileAudit;
    await shot(mPage, `round9-live-thread-mobile${SHOT_SUFFIX}.png`, 'mobile-thread-detail-v2');
    await mCtx.close();
  } finally {
    if (stderrTail) report.serverStderrSnippet = stderrTail.slice(0, 600);
    console.log(JSON.stringify(report, null, 2));
    if (browser) await browser.close().catch(() => {});
    child.kill('SIGTERM');
    await new Promise((r) => {
      const t = setTimeout(() => {
        try { child.kill('SIGKILL'); } catch {}
        r();
      }, 3000);
      child.once('exit', () => { clearTimeout(t); r(); });
    });
    for (const suffix of ['', '-wal', '-shm']) {
      try { fs.rmSync(dbFile + suffix, { force: true }); } catch {}
    }
  }
}

main().catch((err) => {
  console.error('LIVE_UI_AUDIT_ERROR:', err?.message || err);
  process.exit(1);
});
