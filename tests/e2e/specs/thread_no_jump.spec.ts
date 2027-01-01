import { expect, test, type Page } from '@playwright/test';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { acceptDisclaimer } from '../helpers/app';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const WEB_DIST_DIR = path.resolve(__dirname, '../../../apps/web/dist');

const MIME_TYPES: Record<string, string> = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.svg': 'image/svg+xml',
  '.png': 'image/png',
  '.jpg': 'image/jpeg',
  '.jpeg': 'image/jpeg',
  '.webp': 'image/webp',
  '.json': 'application/json; charset=utf-8',
  '.woff2': 'font/woff2',
};

function startStaticDistServer(): Promise<{ url: string; close: () => Promise<void> }> {
  return new Promise((resolve, reject) => {
    const server = http.createServer((req, res) => {
      const reqPath = (req.url ?? '/').split('?')[0];
      if (reqPath.startsWith('/api/')) {
        res.statusCode = 404;
        res.end('{}');
        return;
      }
      const normalized = reqPath === '/' ? '/index.html' : reqPath;
      const fullPath = path.join(WEB_DIST_DIR, path.normalize(normalized));
      const target =
        fullPath.startsWith(WEB_DIST_DIR) && fs.existsSync(fullPath) && fs.statSync(fullPath).isFile()
          ? fullPath
          : path.join(WEB_DIST_DIR, 'index.html');
      const ext = path.extname(target).toLowerCase();
      res.setHeader('Content-Type', MIME_TYPES[ext] ?? 'application/octet-stream');
      fs.createReadStream(target).pipe(res);
    });
    server.on('error', reject);
    server.listen(0, '127.0.0.1', () => {
      const addr = server.address();
      if (!addr || typeof addr !== 'object') {
        reject(new Error('无法获取静态服务器端口'));
        return;
      }
      resolve({
        url: `http://127.0.0.1:${addr.port}`,
        close: () => new Promise<void>((done) => server.close(() => done())),
      });
    });
  });
}

function makeSvgDataBuffer(w: number, h: number, bg: string, label: string): Buffer {
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}"><rect width="${w}" height="${h}" fill="${bg}"/><text x="50%" y="50%" dominant-baseline="middle" text-anchor="middle" fill="#fff" font-size="32" font-family="sans-serif">${label}</text></svg>`;
  return Buffer.from(svg, 'utf8');
}

const NOW_SEC = Math.floor(Date.now() / 1000) - 3600;
const FORUM_FID = 10001;
const FORUM_NAME = '城市漫游';

const IMG_BASE = 'http://img.fixture.local';
const IMAGE_FIXTURES: Record<string, { w: number; h: number; bg: string; label: string }> = {
  '/forum-avatar.svg': { w: 120, h: 120, bg: '#2563eb', label: '城' },
  '/author-1.svg': { w: 96, h: 96, bg: '#0f766e', label: '月' },
  '/single-thumb.svg': { w: 800, h: 500, bg: '#334155', label: '单图' },
  '/single-alt-thumb.svg': { w: 800, h: 500, bg: '#1e3a8a', label: '单图-HD' },
  '/multi-1.svg': { w: 600, h: 600, bg: '#475569', label: '图1' },
  '/multi-2.svg': { w: 600, h: 600, bg: '#0369a1', label: '图2' },
  '/multi-3.svg': { w: 600, h: 600, bg: '#4338ca', label: '图3' },
  '/multi-1-alt.svg': { w: 600, h: 600, bg: '#1e293b', label: '图1-HD' },
  '/multi-2-alt.svg': { w: 600, h: 600, bg: '#075985', label: '图2-HD' },
  '/multi-3-alt.svg': { w: 600, h: 600, bg: '#3730a3', label: '图3-HD' },
};

const AUTHOR = {
  portrait: 'tb.1.luna',
  user_id: 1001,
  tieba_uid: 2001,
  user_name: 'luna_walk',
  nick_name: '月光晒台',
  avatar_url: `${IMG_BASE}/author-1.svg`,
  level: 12,
  ip_location: '浙江',
  is_bawu: false,
  local_note: null,
};

interface FixtureCase {
  tid: number;
  label: string;
  title: string;
  snippet: string;
  fullContent: string;
  is_good: boolean;
  is_top: boolean;
  reply_num: number;
  view_num: number;
  agree_num: number;
  images: Array<{ thumb_url: string; origin_url: string; width: number | null; height: number | null }>;
  detailImages: Array<{ thumb_url: string; origin_url: string; width: number | null; height: number | null }>;
  homeOriginImages?: string[];
}

const CASES: FixtureCase[] = [
  {
    tid: 9001,
    label: 'plain',
    title: '周末老街徒步路线分享',
    snippet: '从东门走到西门大约五公里，沿途咖啡馆和书店都很安静。',
    fullContent: '从东门走到西门大约五公里，沿途咖啡馆和书店都很安静。\n\n建议下午四点出发，光线最柔和，也能顺便看日落。',
    is_good: false,
    is_top: false,
    reply_num: 18,
    view_num: 320,
    agree_num: 9,
    images: [],
    detailImages: [],
  },
  {
    tid: 9002,
    label: 'single-image',
    title: '雨后的石板路倒影',
    snippet: '刚停雨时拍到的路灯倒影，色彩很舒服。',
    fullContent: '刚停雨时拍到的路灯倒影，色彩很舒服。\n参数：35mm f/2.0 ISO 400。',
    is_good: false,
    is_top: false,
    reply_num: 42,
    view_num: 890,
    agree_num: 31,
    images: [
      {
        thumb_url: `${IMG_BASE}/single-thumb.svg`,
        origin_url: `${IMG_BASE}/single-thumb.svg`,
        width: 800,
        height: 500,
      },
    ],
    detailImages: [
      {
        thumb_url: `${IMG_BASE}/single-thumb.svg`,
        origin_url: `${IMG_BASE}/single-thumb.svg`,
        width: 800,
        height: 500,
      },
    ],
    homeOriginImages: [`${IMG_BASE}/single-thumb.svg`],
  },
  {
    tid: 9003,
    label: 'multi-image',
    title: '三张夜景试拍对比',
    snippet: '分别是江边、桥下和巷口三个机位，大家觉得哪张最好？',
    fullContent: '分别是江边、桥下和巷口三个机位，大家觉得哪张最好？\n欢迎留言说说构图建议。',
    is_good: false,
    is_top: false,
    reply_num: 65,
    view_num: 1520,
    agree_num: 54,
    images: [
      { thumb_url: `${IMG_BASE}/multi-1.svg`, origin_url: `${IMG_BASE}/multi-1.svg`, width: 600, height: 600 },
      { thumb_url: `${IMG_BASE}/multi-2.svg`, origin_url: `${IMG_BASE}/multi-2.svg`, width: 600, height: 600 },
      { thumb_url: `${IMG_BASE}/multi-3.svg`, origin_url: `${IMG_BASE}/multi-3.svg`, width: 600, height: 600 },
    ],
    detailImages: [
      { thumb_url: `${IMG_BASE}/multi-1-alt.svg`, origin_url: `${IMG_BASE}/multi-1.svg`, width: 600, height: 600 },
      { thumb_url: `${IMG_BASE}/multi-2-alt.svg`, origin_url: `${IMG_BASE}/multi-2.svg`, width: 600, height: 600 },
      { thumb_url: `${IMG_BASE}/multi-3-alt.svg`, origin_url: `${IMG_BASE}/multi-3.svg`, width: 600, height: 600 },
    ],
    homeOriginImages: [
      `${IMG_BASE}/multi-1.svg`,
      `${IMG_BASE}/multi-2.svg`,
      `${IMG_BASE}/multi-3.svg`,
    ],
  },
  {
    tid: 9004,
    label: 'good-top',
    title: '城市漫游吧置顶精华指南',
    snippet: '新来的朋友先看这篇，整理了本吧常聊的路线与发帖说明。',
    fullContent: '新来的朋友先看这篇，整理了本吧常聊的路线与发帖说明。\n\n遇到疑问可以直接在本帖回复。',
    is_good: true,
    is_top: true,
    reply_num: 128,
    view_num: 9420,
    agree_num: 210,
    images: [],
    detailImages: [],
  },
];

function makeThreadSummary(c: FixtureCase) {
  return {
    tid: c.tid,
    fid: FORUM_FID,
    fname: FORUM_NAME,
    title: c.title,
    snippet: c.snippet,
    author: AUTHOR,
    reply_num: c.reply_num,
    view_num: c.view_num,
    agree_num: c.agree_num,
    create_time: NOW_SEC,
    last_time: NOW_SEC + 300,
    is_top: c.is_top,
    is_good: c.is_good,
    is_ad: false,
    images: c.images,
    badges: [],
    display_mode: 'normal',
  };
}

function makeThreadDetail(c: FixtureCase) {
  const thread = makeThreadSummary(c);
  return {
    thread,
    posts: [
      {
        pid: c.tid * 10 + 1,
        tid: c.tid,
        fid: FORUM_FID,
        floor: 1,
        author: AUTHOR,
        content: c.fullContent,
        images: c.detailImages,
        videos: [],
        create_time: NOW_SEC,
        agree_num: c.agree_num,
        sub_comment_num: 0,
        comments: [],
        is_thread_author: true,
        badges: [],
        display_mode: 'normal',
      },
      {
        pid: c.tid * 10 + 2,
        tid: c.tid,
        fid: FORUM_FID,
        floor: 2,
        author: { ...AUTHOR, portrait: 'tb.1.echo', nick_name: '晚风吹过', level: 8, ip_location: '上海' },
        content: '写得很实用，周末也去走一圈！',
        images: [],
        videos: [],
        create_time: NOW_SEC + 600,
        agree_num: 3,
        sub_comment_num: 0,
        comments: [],
        is_thread_author: false,
        badges: [],
        display_mode: 'normal',
      },
    ],
    video: null,
    page: 1,
    total_pages: 1,
    has_more: false,
  };
}

function makePersonalizedItem(c: FixtureCase) {
  return {
    tid: c.tid,
    fid: FORUM_FID,
    fname: FORUM_NAME,
    title: c.title,
    excerpt: c.snippet,
    author_name: AUTHOR.nick_name,
    author_portrait: AUTHOR.portrait,
    author_avatar: AUTHOR.avatar_url,
    reply_num: c.reply_num,
    agree_num: c.agree_num,
    view_num: c.view_num,
    create_time: NOW_SEC,
    last_time: NOW_SEC + 300,
    images: c.homeOriginImages ?? [],
    is_good: c.is_good,
    forum_avatar: `${IMG_BASE}/forum-avatar.svg`,
    forum_member_num: 12000,
    forum_post_num: 340000,
    is_forum_followed: true,
    share_num: 5,
    hot_topic_id: 0,
    hot_topic_name: '',
    hot_topic_rank: 0,
    hot_topic_tag: '',
  };
}

interface BoxSnap {
  y: number;
  x: number;
  w: number;
  h: number;
}

interface OpSnapshot {
  testId: string | null;
  section: BoxSnap | null;
  metaRow: BoxSnap | null;
  authorRow: BoxSnap | null;
  title: BoxSnap | null;
  body: BoxSnap | null;
  bodyStyle: { fontSize: string; lineHeight: string; color: string; whiteSpace: string } | null;
  imageWrap: BoxSnap | null;
  imgCount: number;
  actionBar: BoxSnap | null;
  divider: BoxSnap | null;
  filterBar: BoxSnap | null;
  sameCheck?: {
    section: boolean;
    title: boolean;
    authorRow: boolean;
    actionBar: boolean;
    filterBar: boolean;
    firstImg: boolean;
  };
  cls: number;
}

async function setupMocks(page: Page, threadGate: () => Promise<void>, altThumbDelayMs = 0) {
  await page.route(`${IMG_BASE}/**`, async (route) => {
    const pathname = new URL(route.request().url()).pathname;
    const spec = IMAGE_FIXTURES[pathname];
    if (!spec) {
      await route.fulfill({ status: 404, body: '' });
      return;
    }
    if (altThumbDelayMs > 0 && pathname.includes('-alt')) {
      await new Promise((r) => setTimeout(r, altThumbDelayMs));
    }
    await route.fulfill({
      status: 200,
      contentType: 'image/svg+xml',
      body: makeSvgDataBuffer(spec.w, spec.h, spec.bg, spec.label),
    });
  });

  await page.route('**/api/**', async (route) => {
    const url = new URL(route.request().url());
    const p = url.pathname;
    if (p === '/api/health') {
      return route.fulfill({ json: { ok: true } });
    }
    if (p === '/api/accounts') {
      return route.fulfill({ json: [] });
    }
    if (p === '/api/forums') {
      return route.fulfill({
        json: [
          {
            fid: FORUM_FID,
            fname: FORUM_NAME,
            avatar_url: `${IMG_BASE}/forum-avatar.svg`,
            is_enabled: true,
            member_num: 12000,
            post_num: 340000,
          },
        ],
      });
    }
    if (p === '/api/feed/personalized') {
      return route.fulfill({
        json: {
          items: CASES.map(makePersonalizedItem),
          page: 1,
          has_more: false,
        },
      });
    }
    if (p === `/api/forums/${FORUM_FID}`) {
      return route.fulfill({
        json: {
          fid: FORUM_FID,
          fname: FORUM_NAME,
          avatar_url: `${IMG_BASE}/forum-avatar.svg`,
          is_enabled: true,
          member_num: 12000,
          post_num: 340000,
        },
      });
    }
    if (p === `/api/forums/${FORUM_FID}/threads`) {
      return route.fulfill({
        json: {
          threads: CASES.map(makeThreadSummary),
          items: CASES.map(makeThreadSummary),
          has_more: false,
        },
      });
    }
    const threadMatch = p.match(/^\/api\/threads\/(\d+)$/);
    if (threadMatch) {
      const tid = Number(threadMatch[1]);
      const found = CASES.find((c) => c.tid === tid);
      await threadGate();
      if (!found) return route.fulfill({ status: 404, json: { error: 'not found' } });
      return route.fulfill({ json: makeThreadDetail(found) });
    }
    if (p === '/api/bookmarks' || p === '/api/history' || p === '/api/rules' || p === '/api/reviews' || p === '/api/batch-jobs' || p === '/api/loop-bans' || p === '/api/hot-topics') {
      return route.fulfill({ json: [] });
    }
    if (p === '/api/sign/forums') {
      return route.fulfill({ json: { forums: [], synced_at: null } });
    }
    if (p === '/api/patrol/status') {
      return route.fulfill({ json: { running: false, paused: false } });
    }
    if (p === '/api/messages/summary') {
      return route.fulfill({ json: { reply_unread: 0, mention_unread: 0, agree_unread: 0, fans_unread: 0, pm_unread: 0, official_unread: 0 } });
    }
    if (p === '/api/moderation/reminders') {
      return route.fulfill({ json: { pending_reviews: 0, pending_appeals: 0 } });
    }
    return route.fulfill({ json: {} });
  });
}

async function captureAndMarkNodes(page: Page): Promise<OpSnapshot> {
  return page.evaluate(() => {
    const rect = (el: Element | null): BoxSnap | null => {
      if (!el) return null;
      const r = el.getBoundingClientRect();
      return {
        x: Math.round(r.x * 100) / 100,
        y: Math.round(r.y * 100) / 100,
        w: Math.round(r.width * 100) / 100,
        h: Math.round(r.height * 100) / 100,
      };
    };
    const isVisible = (el: Element) => {
      const r = el.getBoundingClientRect();
      return el.getClientRects().length > 0 && r.width > 0 && r.height > 0;
    };
    const section =
      Array.from(document.querySelectorAll('[data-testid="thread-op-preview"], [data-testid="thread-op-section"]')).find(isVisible) ?? null;
    const title = section?.querySelector('h1') ?? null;
    const authorImg = section?.querySelector('div.flex.items-center.gap-2\\.5') ?? null;
    const metaRow = section && section.firstElementChild !== authorImg ? section.firstElementChild : null;
    const body = section?.querySelector('.read') ?? null;
    const imgBtn = section?.querySelector('button[aria-label*="图"]') ?? null;
    const imageWrap = section?.querySelector('div.\\@container') ?? imgBtn;
    const actionBar = section?.querySelector('div.mt-4.grid.grid-cols-3') ?? null;
    const divider = section?.nextElementSibling ?? null;
    const filterBar = divider?.nextElementSibling?.matches('.sticky.top-0')
      ? divider.nextElementSibling
      : divider?.nextElementSibling?.nextElementSibling?.matches('.sticky.top-0')
        ? divider.nextElementSibling.nextElementSibling
        : null;
    const bodyStyleRaw = body ? getComputedStyle(body) : null;
    const firstImg = imageWrap?.querySelector('img:not([aria-hidden="true"])') ?? null;

    (window as unknown as Record<string, unknown>).__opNodes = {
      section,
      title,
      authorRow: authorImg,
      actionBar,
      filterBar,
      firstImg,
    };

    return {
      testId: section?.getAttribute('data-testid') ?? null,
      section: rect(section),
      metaRow: rect(metaRow),
      authorRow: rect(authorImg),
      title: rect(title),
      body: rect(body),
      bodyStyle: bodyStyleRaw
        ? {
            fontSize: bodyStyleRaw.fontSize,
            lineHeight: bodyStyleRaw.lineHeight,
            color: bodyStyleRaw.color,
            whiteSpace: bodyStyleRaw.whiteSpace,
          }
        : null,
      imageWrap: rect(imageWrap),
      imgCount: section ? section.querySelectorAll('button[aria-label*="图"]').length : 0,
      actionBar: rect(actionBar),
      divider: rect(divider),
      filterBar: rect(filterBar),
      cls: Number((window as unknown as Record<string, number>).__clsScore ?? 0),
    };
  });
}

async function captureAfterAndCompare(page: Page): Promise<OpSnapshot> {
  return page.evaluate(() => {
    const rect = (el: Element | null): BoxSnap | null => {
      if (!el) return null;
      const r = el.getBoundingClientRect();
      return {
        x: Math.round(r.x * 100) / 100,
        y: Math.round(r.y * 100) / 100,
        w: Math.round(r.width * 100) / 100,
        h: Math.round(r.height * 100) / 100,
      };
    };
    const isVisible = (el: Element) => {
      const r = el.getBoundingClientRect();
      return el.getClientRects().length > 0 && r.width > 0 && r.height > 0;
    };
    const section =
      Array.from(document.querySelectorAll('[data-testid="thread-op-preview"], [data-testid="thread-op-section"]')).find(isVisible) ?? null;
    const title = section?.querySelector('h1') ?? null;
    const authorImg = section?.querySelector('div.flex.items-center.gap-2\\.5') ?? null;
    const metaRow = section && section.firstElementChild !== authorImg ? section.firstElementChild : null;
    const body = section?.querySelector('.read') ?? null;
    const imgBtn = section?.querySelector('button[aria-label*="图"]') ?? null;
    const imageWrap = section?.querySelector('div.\\@container') ?? imgBtn;
    const actionBar = section?.querySelector('div.mt-4.grid.grid-cols-3') ?? null;
    const divider = section?.nextElementSibling ?? null;
    const filterBar = divider?.nextElementSibling?.matches('.sticky.top-0')
      ? divider.nextElementSibling
      : divider?.nextElementSibling?.nextElementSibling?.matches('.sticky.top-0')
        ? divider.nextElementSibling.nextElementSibling
        : null;
    const bodyStyleRaw = body ? getComputedStyle(body) : null;
    const firstImg = imageWrap?.querySelector('img:not([aria-hidden="true"])') ?? null;
    const prev = ((window as unknown as Record<string, Record<string, Element | null>>).__opNodes) ?? {};

    return {
      testId: section?.getAttribute('data-testid') ?? null,
      section: rect(section),
      metaRow: rect(metaRow),
      authorRow: rect(authorImg),
      title: rect(title),
      body: rect(body),
      bodyStyle: bodyStyleRaw
        ? {
            fontSize: bodyStyleRaw.fontSize,
            lineHeight: bodyStyleRaw.lineHeight,
            color: bodyStyleRaw.color,
            whiteSpace: bodyStyleRaw.whiteSpace,
          }
        : null,
      imageWrap: rect(imageWrap),
      imgCount: section ? section.querySelectorAll('button[aria-label*="图"]').length : 0,
      actionBar: rect(actionBar),
      divider: rect(divider),
      filterBar: rect(filterBar),
      sameCheck: {
        section: !!section && prev.section === section,
        title: !!title && prev.title === title,
        authorRow: !!authorImg && prev.authorRow === authorImg,
        actionBar: !!actionBar && prev.actionBar === actionBar,
        filterBar: !!filterBar && prev.filterBar === filterBar,
        firstImg: firstImg ? prev.firstImg === firstImg : !prev.firstImg,
      },
      cls: Number((window as unknown as Record<string, number>).__clsScore ?? 0),
    };
  });
}

function diffBox(a: BoxSnap | null, b: BoxSnap | null) {
  if (!a && !b) return { dx: 0, dy: 0, dw: 0, dh: 0, missing: false };
  if (!a || !b) return { dx: NaN, dy: NaN, dw: NaN, dh: NaN, missing: true, before: a, after: b };
  return {
    dx: Math.round((b.x - a.x) * 100) / 100,
    dy: Math.round((b.y - a.y) * 100) / 100,
    dw: Math.round((b.w - a.w) * 100) / 100,
    dh: Math.round((b.h - a.h) * 100) / 100,
    missing: false,
  };
}

let staticServer: { url: string; close: () => Promise<void> };
test.beforeAll(async () => {
  staticServer = await startStaticDistServer();
});
test.afterAll(async () => {
  await staticServer.close();
});

for (const vp of [
  { name: 'mobile-390x844', viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true },
  { name: 'desktop-1280x800', viewport: { width: 1280, height: 800 }, isMobile: false, hasTouch: false },
]) {
  test.describe(`Thread preview→loaded zero jump (${vp.name})`, () => {
    test.use({ viewport: vp.viewport, isMobile: vp.isMobile, hasTouch: vp.hasTouch });

    test('首页推荐流进入帖子（纯文本/单图/多图/置顶精华）像素零跳动且 DOM 不重建', async ({ page }) => {
      let releaseThread: (() => void) | null = null;
      await setupMocks(
        page,
        async () => {
          await new Promise<void>((resolve) => {
            releaseThread = resolve;
            setTimeout(resolve, 1500);
          });
        },
        300,
      );

      await acceptDisclaimer(page.context());
      await page.goto(staticServer.url, { waitUntil: 'domcontentloaded' });
      await page.getByText(CASES[0].title).first().waitFor({ state: 'visible' });

      const report: Record<string, unknown> = {};

      for (const c of CASES) {
        // 确保首页卡片图片先加载进缓存
        if (c.homeOriginImages?.length) {
          await page.waitForTimeout(100);
        }
        await page.evaluate(() => {
          (window as unknown as Record<string, number>).__clsScore = 0;
          const prevObs = (window as unknown as Record<string, PerformanceObserver | undefined>).__clsObs;
          prevObs?.disconnect();
          const obs = new PerformanceObserver((list) => {
            for (const entry of list.getEntries()) {
              const e = entry as PerformanceEntry & { value?: number; hadRecentInput?: boolean };
              if (!e.hadRecentInput) {
                (window as unknown as Record<string, number>).__clsScore += e.value ?? 0;
              }
            }
          });
          obs.observe({ type: 'layout-shift', buffered: false });
          (window as unknown as Record<string, PerformanceObserver>).__clsObs = obs;
        });

        await page.getByText(c.title).first().click();
        await page.locator('[data-testid="thread-op-preview"], [data-testid="thread-op-section"]').first().waitFor({ state: 'visible' });
        await page.evaluate(async () => {
          const isVisible = (el: Element) => {
            const r = el.getBoundingClientRect();
            return el.getClientRects().length > 0 && r.width > 0 && r.height > 0;
          };
          await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
          const section = Array.from(
            document.querySelectorAll('[data-testid="thread-op-preview"], [data-testid="thread-op-section"]'),
          ).find(isVisible);
          const imgs = Array.from(section?.querySelectorAll('img') ?? []);
          await Promise.race([
            Promise.all(
              imgs.map((img) =>
                (img as HTMLImageElement).complete
                  ? Promise.resolve()
                  : new Promise((res) => {
                      img.addEventListener('load', res, { once: true });
                      img.addEventListener('error', res, { once: true });
                    }),
              ),
            ),
            new Promise((res) => setTimeout(res, 1000)),
          ]);
          await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
        });

        const before = await captureAndMarkNodes(page);

        // 释放延迟的 GET /api/threads/:tid 响应
        await page.waitForTimeout(60);
        const gate = releaseThread as (() => void) | null;
        if (gate) gate();
        releaseThread = null;

        await page.locator('[data-testid="thread-op-section"]').waitFor({ state: 'visible' });
        await page.evaluate(async () => {
          await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
        });
        const after = await captureAfterAndCompare(page);

        // 如果多图替换了缩略图 URL，额外等新图解码完成，验证全程无高度塌缩/闪白
        const imgAfterLoad = await page.evaluate(async () => {
          const isVisible = (el: Element) => {
            const r = el.getBoundingClientRect();
            return el.getClientRects().length > 0 && r.width > 0 && r.height > 0;
          };
          const section = Array.from(document.querySelectorAll('[data-testid="thread-op-section"]')).find(isVisible);
          const imgs = Array.from(section?.querySelectorAll('img') ?? []);
          await Promise.race([
            Promise.all(
              imgs.map((img) =>
                (img as HTMLImageElement).complete
                  ? Promise.resolve()
                  : new Promise((res) => {
                      img.addEventListener('load', res, { once: true });
                      img.addEventListener('error', res, { once: true });
                    }),
              ),
            ),
            new Promise((res) => setTimeout(res, 1500)),
          ]);
          await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
          const imgBtn = section?.querySelector('button[aria-label*="图"]') ?? null;
          const wrap = section?.querySelector('div.\\@container') ?? imgBtn;
          const r = wrap?.getBoundingClientRect();
          return {
            wrap: r ? { x: Math.round(r.x * 100) / 100, y: Math.round(r.y * 100) / 100, w: Math.round(r.width * 100) / 100, h: Math.round(r.height * 100) / 100 } : null,
            cls: Number((window as unknown as Record<string, number>).__clsScore ?? 0),
          };
        });

        report[c.label] = {
          before,
          after,
          imgAfterLoad,
          deltas: {
            metaRow: diffBox(before.metaRow, after.metaRow),
            authorRow: diffBox(before.authorRow, after.authorRow),
            title: diffBox(before.title, after.title),
            bodyFirst: diffBox(before.body, after.body),
            imageWrap: diffBox(before.imageWrap, after.imageWrap),
            imageWrapAfterDecode: diffBox(before.imageWrap, imgAfterLoad.wrap),
            actionBar: diffBox(before.actionBar, after.actionBar),
            filterBar: diffBox(before.filterBar, after.filterBar),
          },
          bodyStyleChanged: JSON.stringify(before.bodyStyle) !== JSON.stringify(after.bodyStyle),
          sameCheck: after.sameCheck,
        };

        // 返回首页准备下一个样本
        const backBtn = page.locator('button[aria-label="返回上一页"]:visible').first();
        if (await backBtn.isVisible().catch(() => false)) {
          await backBtn.click();
        } else {
          // 桌面端：关闭当前帖子标签回到首页
          const closeTabBtn = page.locator(`button[aria-label^="关闭 ${c.title}"]`).first();
          if (await closeTabBtn.isVisible().catch(() => false)) {
            await closeTabBtn.click();
          } else {
            await page.locator('button[aria-label="首页"], nav button:has-text("首页"), aside button:has-text("首页")').first().click();
          }
        }
        await page.getByText(CASES[0].title).first().waitFor({ state: 'visible' });
      }

      const summary = Object.fromEntries(
        Object.entries(report).map(([k, raw]) => {
          const v = raw as {
            sameCheck: Record<string, boolean>;
            before: { bodyStyle: unknown; imageWrap?: { h?: number } | null };
            after: { bodyStyle: unknown; imageWrap?: { h?: number } | null };
            imgAfterLoad: { wrap?: { h?: number } | null; cls: number };
            deltas: Record<string, { dx: number; dy: number; dh: number; missing: boolean }>;
          };
          return [
            k,
            {
              same: v.sameCheck,
              bodyStyleBefore: v.before.bodyStyle,
              bodyStyleAfter: v.after.bodyStyle,
              metaDy: v.deltas.metaRow.dy,
              metaMissing: v.deltas.metaRow.missing,
              authorDy: v.deltas.authorRow.dy,
              titleDy: v.deltas.title.dy,
              bodyDy: v.deltas.bodyFirst.dy,
              imgDy: v.deltas.imageWrap.dy,
              imgMissing: v.deltas.imageWrap.missing,
              imgBeforeH: v.before.imageWrap?.h ?? null,
              imgAfterH: v.after.imageWrap?.h ?? null,
              imgDecodedH: v.imgAfterLoad.wrap?.h ?? null,
              actionDh: v.deltas.actionBar.dh,
              actionDy: v.deltas.actionBar.dy,
              filterDh: v.deltas.filterBar.dh,
              filterDy: v.deltas.filterBar.dy,
              filterDx: v.deltas.filterBar.dx,
              cls: v.imgAfterLoad.cls,
            },
          ];
        }),
      );
      console.log(`\n=== [${vp.name}] SUMMARY ===\n` + JSON.stringify(summary, null, 2));

      for (const c of CASES) {
        const entry = report[c.label] as {
          deltas: Record<string, { dx: number; dy: number; dw: number; dh: number; missing: boolean }>;
          bodyStyleChanged: boolean;
          sameCheck: Record<string, boolean>;
          imgAfterLoad: { cls: number };
        };
        expect.soft(entry.sameCheck.section, `${vp.name}/${c.label}: section DOM node should stay mounted`).toBe(true);
        expect.soft(entry.sameCheck.title, `${vp.name}/${c.label}: title DOM node should stay mounted`).toBe(true);
        expect.soft(entry.sameCheck.authorRow, `${vp.name}/${c.label}: authorRow DOM node should stay mounted`).toBe(true);
        expect.soft(entry.sameCheck.actionBar, `${vp.name}/${c.label}: actionBar DOM node should stay mounted`).toBe(true);
        expect.soft(entry.sameCheck.filterBar, `${vp.name}/${c.label}: filterBar DOM node should stay mounted`).toBe(true);
        expect.soft(entry.sameCheck.firstImg, `${vp.name}/${c.label}: active OP img DOM node should stay mounted`).toBe(true);
        expect.soft(entry.bodyStyleChanged, `${vp.name}/${c.label}: body typography/color must not change`).toBe(false);
        for (const anchor of ['metaRow', 'authorRow', 'title'] as const) {
          const d = entry.deltas[anchor];
          expect.soft(d.missing, `${vp.name}/${c.label}: ${anchor} must exist in both states`).toBe(false);
          if (!d.missing) {
            expect.soft(Math.abs(d.dy), `${vp.name}/${c.label}: ${anchor}.dy=${d.dy}`).toBeLessThanOrEqual(1);
            expect.soft(Math.abs(d.dx), `${vp.name}/${c.label}: ${anchor}.dx=${d.dx}`).toBeLessThanOrEqual(1);
          }
        }
        // body height may grow downwards when fullContent has more lines than snippet; its top y & left x must not move
        expect.soft(Math.abs(entry.deltas.bodyFirst.dy), `${vp.name}/${c.label}: body.dy`).toBeLessThanOrEqual(1);
        expect.soft(Math.abs(entry.deltas.bodyFirst.dx), `${vp.name}/${c.label}: body.dx`).toBeLessThanOrEqual(1);
        // image container height must stay stable (no collapse/flash) and only move down by exact text growth above it
        if (c.homeOriginImages?.length) {
          const bodyGrowth = entry.deltas.bodyFirst.missing ? 0 : entry.deltas.bodyFirst.dh;
          for (const anchor of ['imageWrap', 'imageWrapAfterDecode'] as const) {
            const d = entry.deltas[anchor];
            expect.soft(d.missing, `${vp.name}/${c.label}: ${anchor} must exist in both states`).toBe(false);
            if (!d.missing) {
              expect.soft(Math.abs(d.dx), `${vp.name}/${c.label}: ${anchor}.dx=${d.dx}`).toBeLessThanOrEqual(1);
              expect.soft(Math.abs(d.dh), `${vp.name}/${c.label}: ${anchor}.dh=${d.dh}`).toBeLessThanOrEqual(1);
              expect.soft(Math.abs(d.dy - bodyGrowth), `${vp.name}/${c.label}: ${anchor}.dy(${d.dy}) - bodyGrowth(${bodyGrowth})`).toBeLessThanOrEqual(1);
            }
          }
        }
        expect.soft(Math.abs(entry.deltas.actionBar.dh), `${vp.name}/${c.label}: actionBar.dh`).toBeLessThanOrEqual(1);
        expect.soft(Math.abs(entry.deltas.filterBar.dh), `${vp.name}/${c.label}: filterBar.dh`).toBeLessThanOrEqual(1);
        expect.soft(Math.abs(entry.deltas.filterBar.dx), `${vp.name}/${c.label}: filterBar.dx`).toBeLessThanOrEqual(1);
        expect.soft(entry.deltas.filterBar.missing, `${vp.name}/${c.label}: filterBar missing`).toBe(false);
      }
    });
  });
}

for (const vp of [
  { name: 'mobile-390x480', viewport: { width: 390, height: 480 }, isMobile: true, hasTouch: true },
  { name: 'desktop-1280x480', viewport: { width: 1280, height: 480 }, isMobile: false, hasTouch: false },
]) {
  test.describe(`Thread 加载期间滚动位置保持 (${vp.name})`, () => {
    test.use({ viewport: vp.viewport, isMobile: vp.isMobile, hasTouch: vp.hasTouch });

    test('读者往下滚之后详情接口才返回，不弹回页首', async ({ page }) => {
      let release = () => {};
      const gate = new Promise<void>((resolve) => (release = resolve));
      await setupMocks(page, () => gate);
      await acceptDisclaimer(page.context());
      await page.goto(staticServer.url, { waitUntil: 'domcontentloaded' });
      await page.getByText(CASES[2].title).first().click();

      const preview = page.locator('[data-testid="thread-op-preview"]');
      await preview.waitFor({ state: 'visible' });
      const scroller = page.locator('[data-pull-refresh]').filter({ has: preview });
      await scroller.evaluate((el) => (el.scrollTop = 160));
      const before = await scroller.evaluate((el) => el.scrollTop);
      expect(before).toBeGreaterThan(0);

      release();
      await page.getByText('写得很实用').waitFor();
      await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
      const after = await page
        .locator('[data-pull-refresh]')
        .filter({ has: page.locator('[data-testid="thread-op-section"]') })
        .evaluate((el) => el.scrollTop);
      // 完整正文比摘要长时，浏览器滚动锚定会把位置往下补偿；只要求不往回跳
      expect(after).toBeGreaterThanOrEqual(before - 1);
    });
  });
}
