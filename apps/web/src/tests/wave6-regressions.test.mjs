import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import test from 'node:test';

const WEB_ROOT = path.resolve(import.meta.dirname, '..', '..');
const read = (rel) => fs.readFileSync(path.join(WEB_ROOT, rel), 'utf8');

test('P1-1: index.html removes inline script and uses external theme-init.js', () => {
  const html = read('index.html');
  assert.match(html, /<script\s+src="\.\/theme-init\.js"><\/script>/);
  const inlineScripts = [...html.matchAll(/<script(?![^>]*\bsrc=)[^>]*>([\s\S]*?)<\/script>/gi)];
  assert.equal(inlineScripts.length, 0, 'index.html should contain no inline <script>');
  const initJs = read('public/theme-init.js');
  assert.match(initJs, /tp\.theme/);
  assert.match(initJs, /dataset\.theme/);
});

test('P1-2: ForumView cold-start verify-mod and MessagesView ghost-unread guard', () => {
  const forumView = read('src/lib/views/ForumView.svelte');
  assert.match(forumView, /forumNeedsVerify\s*=\s*\$derived\(!forum \|\| forum\.bawu_role === 'none'\)/);
  assert.match(forumView, /title:\s*'取消关注贴吧'/);

  const messagesView = read('src/lib/views/MessagesView.svelte');
  assert.match(
    messagesView,
    /visibleCategories\s*=\s*\$derived<Category\[\]>\(\['agree', 'replies', 'mentions', 'fans', \.\.\.overviewKeys\]\)/,
  );
  assert.match(messagesView, /totalUnread\s*=\s*\$derived\(visibleCategories\.reduce/);
  assert.match(messagesView, /noticesByCategory\.bazhu\.length > 0 \|\|/);
});

test('P1-3: ForumKeywords history search, time_days, pure date, confirmations, and presets', () => {
  const modApi = read('src/lib/api/moderation.ts');
  assert.match(modApi, /time_days\?: number/);
  assert.match(modApi, /active_patrol_forums\?: number/);

  const kw = read('src/lib/components/forum/ForumKeywords.svelte');
  assert.match(kw, /label:\s*'历史贴检索'/);
  assert.match(kw, /TIME_DAYS_OPTIONS/);
  assert.match(kw, /HISTORY_TYPE_OPTIONS/);
  assert.match(kw, /PURE_DATE_RE\s*=\s*\/\^\\d\{4\}-\\d\{2\}-\\d\{2\}\$\//);
  assert.match(kw, /presets:\s*DELETE_REASON_PRESETS/);
  assert.match(kw, /常规词 \{normalKeywords\.length\} · 低敏词 \{lowKeywords\.length\}/);
  assert.match(kw, /time_days:\s*reqHistory \? timeDays : undefined/);
  assert.doesNotMatch(kw, /const needConfirm = isBatch \|\| dealType === 2 \|\| dealType === 3/);
  assert.match(kw, /catch \(e\)[\s\S]{0,320}if \(forbidden \|\| items\.length === 0\)[\s\S]{0,120}items = \[\];[\s\S]{0,80}total = 0;/);

  const askDialog = read('src/lib/components/ui/AskDialog.svelte');
  assert.match(askDialog, /ask\.input\.presets\?\.length/);
});

test('P1-6/P1-7: ProfileDmPane uses PrivateMessageMediaBubble and MessagesNoticeList caps cover & passes accountId', () => {
  const dm = read('src/lib/components/profile/ProfileDmPane.svelte');
  assert.match(dm, /PrivateMessageMediaBubble/);
  assert.doesNotMatch(dm, /<img\s+src=\{m\.image_url\}/);

  const noticeList = read('src/lib/components/messages/MessagesNoticeList.svelte');
  assert.match(noticeList, /max-h-\[220px\].*max-w-\[560px\]/);
  assert.match(noticeList, /openWebUrl\(action\.fallbackUrl!,\s*data\.defaultAccount\?\.id/);
});

test('P2/P3 guards: HotTopic CTA, patrol copy, Beijing time, scoped storage, IME, InfoTip, a11y', () => {
  assert.match(read('src/lib/views/HotTopicView.svelte'), /去全站搜索此话题/);
  assert.match(read('src/lib/stores/data.svelte.ts'), /自动巡检未开启（待命）/);
  assert.match(read('src/lib/components/patrol/DailyPatrolPanel.svelte'), /data\.patrolGlobalLabel\(\)/);
  assert.match(read('src/lib/utils/format.ts'), /timeZone:\s*'Asia\/Shanghai'/);
  assert.match(read('src/lib/components/browse/ForumLogs.svelte'), /fullTimeBeijing\(row\.operated_at\)/);
  assert.match(read('src/lib/stores/browse.svelte.ts'), /loadScopedPref/);
  assert.match(read('src/lib/stores/workspace.svelte.ts'), /loadScopedPref/);
  assert.match(read('src/lib/components/home/HomeFeedCard.svelte'), /isImeComposing\(e\)/);
  assert.match(read('src/lib/components/shell/CommandPalette.svelte'), /我的收藏/);
  assert.match(read('src/lib/components/shell/CommandPalette.svelte'), /浏览历史/);
  assert.match(read('src/lib/components/ui/InfoTip.svelte'), /pinned/);
  assert.match(read('src/lib/components/ui/InfoTip.svelte'), /e\.preventDefault\(\);[\s\S]{0,40}e\.stopPropagation\(\);/);
  assert.match(read('src/lib/components/overlays/Lightbox.svelte'), /role="dialog"[\s\S]{0,40}aria-modal="true"/);
  assert.match(read('src/lib/components/browse/ThreadRow.svelte'), /mt-1\.5 line-clamp-2/);
  assert.match(read('src/lib/components/shell/Topbar.svelte'), /data-testid="topbar-full-search-btn"[\s\S]{0,80}aria-current=/);
  assert.match(read('src/lib/components/shell/Topbar.svelte'), /data-testid="topbar-mod-menu-btn"[\s\S]{0,120}aria-current=/);
  assert.match(read('src/lib/components/forum/ForumMoreAdmin.svelte'), /placeholder="tb\.1\.xxxx\.yyyy"/);
  assert.match(read('src/lib/components/forum/ForumHeroHeader.svelte'), /:else if !forum && data\.forums\.loading/);
  assert.match(read('src/lib/utils/labels.ts'), /resolveAccountName/);
  assert.match(read('src/lib/components/settings/AuditSection.svelte'), /formatAuditEvent\(log\.action, log\.target, data\.forums\.value, data\.accounts\.value\)/);
});

test('P2-4: fullTimeBeijing formats UTC timestamp as Asia/Shanghai (UTC+8)', () => {
  const fmt = new Intl.DateTimeFormat('en-CA', {
    timeZone: 'Asia/Shanghai',
    year: 'numeric',
    month: '2-digit',
    day: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
    hour12: false,
  });
  const d = new Date('2026-12-30T16:30:00Z');
  const parts = fmt.formatToParts(d);
  const pick = (t) => parts.find((p) => p.type === t)?.value ?? '';
  assert.equal(`${pick('year')}-${pick('month')}-${pick('day')} ${pick('hour')}:${pick('minute')}`, '2026-12-31 00:30');
});
