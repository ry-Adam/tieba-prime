// 在 apps/web 下执行 node --test src/tests/mobile-back.test.mjs
import assert from 'node:assert/strict';
import { existsSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { beforeEach, test } from 'node:test';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import { build } from 'vite';

// 用客户端编译器运行真实的 Svelte 状态模块，不启动服务器、不写构建产物。
const root = fileURLToPath(new URL('../..', import.meta.url));
const { output } = await build({
  root, configFile: false, base: './', logLevel: 'error',
  resolve: { alias: { $lib: root + '/src/lib' } },
  plugins: [svelte(), {
    name: 'store-test',
    resolveId: (id) => id === 'test-entry' ? id : null,
    load: (id) => id !== 'test-entry' ? null : `
      export { workspace } from '$lib/stores/workspace.svelte';
      export { ui } from '$lib/stores/ui.svelte';
      export { BackStack, isNativeBackActive } from '$lib/stores/back-stack';
      export * from '$lib/utils/emoticons';
    `,
  }],
  build: {
    write: false, target: 'esnext',
    rollupOptions: { input: 'test-entry', preserveEntrySignatures: 'strict' },
  },
});

globalThis.window = Object.assign(new EventTarget(), { innerWidth: 390, innerHeight: 844 });
const { workspace, ui, BackStack, isNativeBackActive, parseRichSegments, lookupTiebaEmoticon, emoticonUrl, EMOJI_PICKER_PRESETS } =
  await import('data:text/javascript;base64,' + Buffer.from(output[0].code).toString('base64'));

beforeEach((t) => {
  ui.endSession();
  workspace.reset();
  window.__tiebaPrimeNativeBack = true;
  globalThis.history = {
    get state() { throw new Error('原生接管后不应访问浏览器历史'); },
  };
  const stack = new BackStack(() => workspace.back(), () => ui.canDismiss || workspace.activeId !== 'home');
  t.after(stack.listen());
  t.after(() => assert.equal(window.__tiebaPrimeHandleBack, undefined));
  t.stack = stack;
});

function backTo(id) {
  assert.equal(window.__tiebaPrimeHandleBack(), true);
  assert.equal(workspace.activeId, id);
}

test('进吧 → 贴吧 → 帖子 → 用户主页 → 助手，依次返回四次', ({ stack }) => {
  workspace.switchRootTab('forums');
  workspace.openForum(7, '贴吧A');
  workspace.openThread({ tid: 1, fid: 7 });
  ui.openProfile('用户甲');
  ui.askAssistant('看看资料');
  stack.sync();
  window.dispatchEvent(new Event('popstate'));
  assert.ok(ui.assistantOpen);
  backTo('thread:1');
  assert.equal(ui.assistantOpen, false);
  assert.equal(ui.profileQuery, '用户甲');
  backTo('thread:1');
  assert.equal(ui.profileQuery, null);
  backTo('forum:7');
  backTo('page:forums');
  backTo('home');
  assert.equal(window.__tiebaPrimeHandleBack(), false);
});

test('进吧 → 贴吧 → 切换到我的 → 设置，返回不激活旧标签', () => {
  workspace.switchRootTab('forums');
  workspace.openForum(7, '贴吧A');
  workspace.switchRootTab('mine');
  workspace.openPage('settings');
  backTo('page:mine');
  assert.ok(workspace.find('forum:7'));
  backTo('home');
});

test('我的 → 吧务工作台 → 规则与巡检 → 高级编辑，逐级返回', () => {
  workspace.switchRootTab('mine');
  workspace.openPage('modhub');
  workspace.openPage('rules');
  workspace.openPage('rules_advanced');
  backTo('page:rules');
  backTo('page:modhub');
  backTo('page:mine');
});

test('连续打开帖子、重复访问同一标签、关闭子页及后台标签', () => {
  workspace.switchRootTab('messages');
  workspace.openThread({ tid: 1 });
  workspace.openThread({ tid: 2 });
  workspace.openThread({ tid: 3 }, { background: true });
  workspace.openPage('search');
  workspace.activate('thread:2');
  backTo('page:search');
  workspace.close('thread:3');
  workspace.close('page:search');
  assert.equal(workspace.activeId, 'thread:2');
  backTo('thread:1');
  backTo('page:messages');
  backTo('home');
});

test('先退灯箱、确认卡、回帖面板，再退助手和档案', async () => {
  ui.openProfile('用户乙');
  ui.askAssistant('查看');
  const release = ui.pushLayer('reply', () => release());
  const question = ui.ask({ title: '继续？', okLabel: '继续' });
  ui.lightbox = { images: ['a'], index: 0 };
  backTo('home');
  assert.equal(ui.lightbox, null);
  assert.ok(ui.asking);
  backTo('home');
  assert.equal((await question).ok, false);
  assert.equal(ui.topLayerId, 'reply');
  backTo('home');
  assert.equal(ui.hasLayer, false);
  assert.ok(ui.assistantOpen);
  backTo('home');
  backTo('home');
  assert.equal(window.__tiebaPrimeHandleBack(), false);
});

test('用户主页打开基本资料与大图预览后，返回优先关大图、再关基本资料，不连带关掉主页', () => {
  workspace.openThread({ tid: 9, fid: 7 });
  ui.openProfile('用户丙');
  let innerPopped = false;
  const release = ui.pushLayer('profile-inner', () => {
    innerPopped = true;
    release();
  });
  ui.profileBasicInfoOpen = true;
  ui.lightbox = { images: ['https://example.org/avatar.jpg'], index: 0 };

  // 第 1 次返回：仅关闭头像大图灯箱
  backTo('thread:9');
  assert.equal(ui.lightbox, null);
  assert.equal(ui.profileBasicInfoOpen, true);
  assert.equal(ui.profileQuery, '用户丙');
  assert.equal(innerPopped, false);

  // 第 2 次返回：仅关闭基本资料，保留用户主页及内部导航层
  backTo('thread:9');
  assert.equal(ui.profileBasicInfoOpen, false);
  assert.equal(ui.profileQuery, '用户丙');
  assert.equal(innerPopped, false);

  // 第 3 次返回：弹出主页内部层
  backTo('thread:9');
  assert.equal(innerPopped, true);
  assert.equal(ui.profileQuery, '用户丙');

  // 第 4 次返回：关闭用户主页
  backTo('thread:9');
  assert.equal(ui.profileQuery, null);
});

test('子视图层先压栈后打开档案/助手抽屉，返回严格按 LIFO 先关抽屉再退底层子视图', () => {
  workspace.switchRootTab('messages');
  let msgDetailOpen = true;
  const releaseMsg = ui.pushLayer('msg-detail', () => {
    msgDetailOpen = false;
    releaseMsg();
  });

  // 在消息子视图上打开用户档案抽屉，再叠加助手抽屉
  ui.openProfile('用户小甲');
  ui.askAssistant('查一下历史');
  assert.equal(ui.drawerOnTop, true);

  // 第 1 次返回：关闭最顶层的助手抽屉，档案与消息子视图保持不变
  backTo('page:messages');
  assert.equal(ui.assistantOpen, false);
  assert.equal(ui.profileQuery, '用户小甲');
  assert.equal(msgDetailOpen, true);
  assert.equal(ui.topLayerId, 'msg-detail');

  // 第 2 次返回：关闭档案抽屉，底层 msg-detail 必须保留不被提前误弹
  backTo('page:messages');
  assert.equal(ui.profileQuery, null);
  assert.equal(msgDetailOpen, true);
  assert.equal(ui.topLayerId, 'msg-detail');

  // 第 3 次返回：弹出 msg-detail
  backTo('page:messages');
  assert.equal(msgDetailOpen, false);
  assert.equal(ui.hasLayer, false);
});

test('抽屉上再叠顶层模态时，返回优先关模态再关抽屉，底层子视图仍保持最后退栈', () => {
  let msgDetailOpen = true;
  const releaseMsg = ui.pushLayer('msg-detail', () => {
    msgDetailOpen = false;
    releaseMsg();
  });
  ui.openProfile('用户小乙');
  let modalOpen = true;
  const releaseModal = ui.pushLayer('modal', () => {
    modalOpen = false;
    releaseModal();
  });
  assert.equal(ui.drawerOnTop, false);

  // 第 1 次返回：先关闭压在档案抽屉上面的模态
  assert.equal(ui.dismissTop(), true);
  assert.equal(modalOpen, false);
  assert.equal(ui.profileQuery, '用户小乙');
  assert.equal(msgDetailOpen, true);

  // 第 2 次返回：关闭档案抽屉
  assert.equal(ui.dismissTop(), true);
  assert.equal(ui.profileQuery, null);
  assert.equal(msgDetailOpen, true);

  // 第 3 次返回：关闭底层 msg-detail
  assert.equal(ui.dismissTop(), true);
  assert.equal(msgDetailOpen, false);
  assert.equal(ui.hasLayer, false);
});

test('全屏视频优先于其他浮层，首页无可退内容时交回系统', (t) => {
  globalThis.document = { exitFullscreen: async () => { ui.fullscreenElement = null; } };
  t.after(() => { delete globalThis.document; });
  ui.fullscreenElement = {};
  ui.paletteOpen = true;
  backTo('home');
  assert.equal(ui.fullscreenElement, null);
  assert.ok(ui.paletteOpen);
  backTo('home');
  assert.equal(window.__tiebaPrimeHandleBack(), false);
});

test('浏览器仅使用一格历史，收回期间进入新页面也不会多退一次', ({ stack }) => {
  window.__tiebaPrimeNativeBack = false;
  let pushes = 0;
  let releases = 0;
  globalThis.history = {
    state: null,
    pushState(state) { assert.equal(this.state, null); this.state = state; pushes++; },
    back() { releases++; },
  };
  const pop = () => {
    history.state = null;
    window.dispatchEvent(new Event('popstate'));
  };
  workspace.switchRootTab('mine');
  stack.sync();
  workspace.openPage('bookmarks');
  stack.sync();
  assert.equal(pushes, 1);
  pop();
  assert.equal(workspace.activeId, 'page:mine');
  assert.equal(pushes, 2);
  workspace.switchRootTab('home');
  stack.sync();
  assert.equal(releases, 1);
  workspace.openPage('history');
  stack.sync();
  pop();
  assert.equal(workspace.activeId, 'page:history');
  assert.equal(pushes, 3);
  pop();
  assert.equal(workspace.activeId, 'home');
  assert.equal(history.state, null);
});

test('原生代码、旧帖方括号、连续数字代码和话题共存', () => {
  const segments = parseRichSegments('#(滑稽)#(阴险)[笑眼]image_emoticon28image_emoticon33#(吃瓜)#(狗头)#话题#');
  assert.deepEqual(segments.map((s) => s.spec?.id ?? s.kind), [25, 16, 22, 28, 33, 86, 94, 'topic']);
  assert.equal(parseRichSegments('[普通标签]')[0].kind, 'text');
  assert.equal(parseRichSegments('https://example.org/image_emoticon25.png')[0].href, 'https://example.org/image_emoticon25.png');
  assert.match(emoticonUrl(102), /^https:\/\/tb2\.bdstatic\.com\//);
  for (const { name, code } of EMOJI_PICKER_PRESETS) {
    const [part] = parseRichSegments(code);
    assert.equal(part.spec.id, lookupTiebaEmoticon(name).id);
    const url = emoticonUrl(part.spec.id);
    assert.ok(url.startsWith('./emoticons/'));
    assert.ok(existsSync(root + '/public/' + url), code);
  }
});


test('安卓 Tauri 容器尚未注入原生标志时也能同步识别并禁止操作 history', () => {
  const prevWindow = globalThis.window;
  const prevNavigator = globalThis.navigator;
  const prevHistory = globalThis.history;
  let pushes = 0;
  let backs = 0;
  globalThis.window = Object.assign(new EventTarget(), {
    __TAURI_INTERNALS__: {},
  });
  Object.defineProperty(globalThis, 'navigator', {
    value: { userAgent: 'Mozilla/5.0 (Linux; Android 14; Xiaomi 14) AppleWebKit/537.36' },
    configurable: true,
  });
  globalThis.history = {
    state: null,
    pushState() {
      pushes++;
    },
    back() {
      backs++;
    },
  };
  try {
    assert.equal(isNativeBackActive(), true);
    const stack = new BackStack(() => true, () => true);
    const stop = stack.listen();
    stack.sync();
    assert.equal(pushes, 0);
    assert.equal(backs, 0);
    stop();
  } finally {
    globalThis.window = prevWindow;
    Object.defineProperty(globalThis, 'navigator', { value: prevNavigator, configurable: true });
    globalThis.history = prevHistory;
  }
});

test('消息和工作台直达吧务子页，系统返回先回本吧帖子页', () => {
  for (const [page, section] of [['messages', 'appeals'], ['modhub', 'blocks']]) {
    workspace.openPage(page);
    workspace.openForum(7, '贴吧A', section);
    assert.equal(workspace.active.section, section);
    assert.equal(workspace.inForumModeration, true);
    backTo('forum:7');
    assert.equal(workspace.active.section, 'feed');
    assert.equal(workspace.inForumModeration, false);
    backTo(`page:${page}`);
  }
});

test('浏览器返回将吧务子页退回本吧帖子页', ({ stack }) => {
  window.__tiebaPrimeNativeBack = false;
  globalThis.history = {
    state: null,
    pushState(state) { this.state = state; },
  };
  workspace.openForum(7, '贴吧A', 'blocks');
  stack.sync();
  assert.equal(history.state.tiebaPrimeBack, true);
  history.state = null;
  window.dispatchEvent(new Event('popstate'));
  assert.equal(workspace.activeId, 'forum:7');
  assert.equal(workspace.active.section, 'feed');
});
