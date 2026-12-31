// 在 apps/web 下执行：node --test src/tests/skeletons-and-optimistic-ui.test.mjs
import assert from 'node:assert/strict';
import fs from 'node:fs';
import test from 'node:test';

const read = (rel) => fs.readFileSync(new URL(`../../${rel}`, import.meta.url), 'utf8');

test('进吧页冷启骨架与帖子列表骨架与真实版式同构', () => {
  const forumView = [
    read('src/lib/views/ForumView.svelte'),
    read('src/lib/components/forum/ForumHeroHeader.svelte'),
    read('src/lib/components/forum/ForumSectionBar.svelte'),
  ].join('\n');
  const feed = read('src/lib/components/browse/Feed.svelte');

  assert.match(forumView, /data-testid="forum-cold-skeleton"/);
  // 冷进吧骨架包含吧头像 + 元信息行 + 4 枚操作药丸 + 5 枚筛选条 + 同构帖子列表
  assert.match(forumView, /size-\[52px\][\s\S]*?h-(?:3\.5|4) w-36[\s\S]*?forum-cold-skeleton|forum-cold-skeleton[\s\S]*?size-\[52px\][\s\S]*?h-(?:3\.5|4) w-36/);
  // 异步元信息未到时固定单行高度占位，消除吧头突然增高跳动
  assert.match(forumView, /min-h-4 truncate[\s\S]*?h-3\.5 w-32 animate-pulse/);
  // 签到与关注点击 0ms 乐观切态，不再卡旋转图标
  assert.match(forumView, /const prevSigned = localSigned;[\s\S]{0,120}localSigned = true;/);
  assert.doesNotMatch(forumView, /LoaderCircle/);

  assert.match(feed, /data-testid="forum-threads-skeleton"/);
  assert.match(feed, /size-8 shrink-0 animate-pulse rounded-full/);
});

test('消息页与私信联系人加载骨架为同构头像+昵称+时间+预览行', () => {
  const messagesView = [
    read('src/lib/views/MessagesView.svelte'),
    read('src/lib/components/messages/MessagesMentionReplyList.svelte'),
    read('src/lib/components/messages/MessagesSocialList.svelte'),
    read('src/lib/components/messages/MessagesNoticeList.svelte'),
  ].join('\n');
  const pmPane = read('src/lib/components/messages/PrivateMessagesPane.svelte');

  assert.match(messagesView, /data-testid="messages-skeleton"/);
  assert.match(messagesView, /size-10 shrink-0 (?:animate-pulse|skeleton) rounded-full/);
  assert.doesNotMatch(messagesView, /h-24 animate-pulse rounded-2xl bg-sunken/);

  assert.match(pmPane, /data-testid="pm-contacts-skeleton"/);
  assert.match(pmPane, /size-9 shrink-0 (?:animate-pulse|skeleton) rounded-full/);
  assert.doesNotMatch(pmPane, /h-14 animate-pulse rounded-lg bg-sunken/);
});

test('搜索页找吧/找人/找贴骨架同构且点帖/进吧/点人写入预览缓存', () => {
  const searchView = [
    read('src/lib/views/SearchView.svelte'),
    read('src/lib/components/search/SearchAllPane.svelte'),
    read('src/lib/components/search/SearchThreadsPane.svelte'),
    read('src/lib/components/search/SearchUsersForumsPane.svelte'),
    read('src/lib/components/search/search-helpers.ts'),
  ].join('\n');

  assert.match(searchView, /data-testid="search-all-skeleton"/);
  assert.match(searchView, /data-testid="search-forums-skeleton"/);
  assert.match(searchView, /data-testid="search-posts-skeleton"/);
  assert.match(searchView, /data-testid="search-users-skeleton"/);
  assert.doesNotMatch(searchView, /h-\[(64|68|72|74)px\] animate-pulse/);

  assert.match(searchView, /swrCache\.seedThreadPreview\(/);
  assert.match(searchView, /swrCache\.seedForumPreview\(/);
  assert.match(searchView, /data\.seedUser\(/);
});

test('个人主页按 Tab 渲染同构骨架并支持私信 0ms 乐观发送与失败回填', () => {
  const drawer = [
    read('src/lib/components/profile/ProfileDrawer.svelte'),
    read('src/lib/components/profile/ProfilePostsPane.svelte'),
    read('src/lib/components/profile/ProfileRelationsPane.svelte'),
    read('src/lib/components/profile/ProfileDmPane.svelte'),
    read('src/lib/components/profile/profile-chat.svelte.ts'),
  ].join('\n');

  assert.match(drawer, /data-testid="profile-posts-skeleton"/);
  assert.match(drawer, /data-testid="profile-forums-skeleton"/);
  assert.match(drawer, /data-testid="profile-people-skeleton"/);
  assert.doesNotMatch(drawer, /skeleton h-14 rounded-xl/);

  assert.match(drawer, /optimisticMsg: PrivateMessageItem/);
  assert.match(drawer, /messages = \[\.\.\.(?:this\.)?messages, optimisticMsg\]/);
  assert.match(drawer, /pendingMsgIds\[m\.msg_id\]/);
  assert.match(drawer, /发送中…/);
});

test('私信发送失败会移除乐观气泡、回填草稿并弹 Toast', () => {
  const pmPane = read('src/lib/components/messages/PrivateMessagesPane.svelte');
  assert.match(pmPane, /messages = messages\.filter\(\(item\) => item\.clientKey !== clientKey\)/);
  assert.match(pmPane, /if \(!draftText\.trim\(\)\) draftText = text;/);
  assert.match(pmPane, /ui\.toast\(reason, 'danger'\)/);
  assert.match(pmPane, /if \(msg\) ui\.toast\(msg, 'danger'\)/);
});

test('帖子页支持回帖/楼中楼/收藏 0ms 乐观上屏、唯一临时 ID 与失败回滚恢复草稿', () => {
  const threadView = [
    read('src/lib/views/ThreadView.svelte'),
    read('src/lib/components/thread/thread-reply.svelte.ts'),
    read('src/lib/components/thread/thread-bookmark.svelte.ts'),
    read('src/lib/components/thread/thread-mutations.ts'),
    read('src/lib/components/thread/ThreadReplyBar.svelte'),
    read('src/lib/components/thread/ThreadOpSection.svelte'),
  ].join('\n');
  const postCard = read('src/lib/components/browse/PostCard.svelte');
  const sheet = read('src/lib/components/browse/FloorCommentsSheet.svelte');

  // 0ms 收起面板并写入唯一负数临时 ID
  assert.match(threadView, /const tempId = -\(Date\.now\(\) \* 100 \+ \+\+(?:this\.)?optimisticReplySeq\);/);
  assert.match(
    threadView,
    /(?:this\.)?replyOpen = false;[\s\S]*?(?:this\.)?pendingReplyIds = \{ \.\.\.(?:this\.)?pendingReplyIds, \[tempId\]: true \};[\s\S]*?await api\.replyThread/,
  );
  // 失败回滚临时条目、恢复草稿并弹 Toast
  assert.match(threadView, /(?:applyRemove|remove)OptimisticComment\([^)]*tempId\)/);
  assert.match(threadView, /(?:applyRemove|remove)OptimisticPost\([^)]*tempId\)/);
  assert.match(threadView, /(?:replyDraft = trimmed|setDraft\(draftKey, trimmed\))/);
  // 收藏 0ms 乐观切换与失败回滚
  assert.match(threadView, /(?:this\.)?bookmark = null;[\s\S]*?await api\.deleteBookmark\(tid\)/);
  assert.match(threadView, /(?:this\.)?bookmark = prev;/);

  // 发送中微状态透传到楼层与楼中楼弹窗
  assert.match(postCard, /pendingIds\?: Record<number, boolean>/);
  assert.match(postCard, /发送中…/);
  assert.match(sheet, /pendingIds\?: Record<number, boolean>/);
  assert.match(sheet, /发送中…/);

  // 点赞高亮态不因 in-flight 而变淡
  assert.doesNotMatch(threadView, /data-testid="op-agree-btn"[\s\S]{0,160}disabled=\{agree\.isBusy/);
  assert.doesNotMatch(postCard, /data-testid="post-agree-btn"[\s\S]{0,240}disabled:opacity-60/);
  assert.doesNotMatch(sheet, /data-testid="sheet-comment-agree-btn"[\s\S]{0,240}disabled:opacity-60/);
});

test('百度 3280005 错误码翻译为自然中文提示', () => {
  const errUtil = read('src/lib/utils/error.ts');
  assert.match(errUtil, /3280005/);
  assert.match(errUtil, /新帖同步中，请稍后几秒再点赞/);
});
