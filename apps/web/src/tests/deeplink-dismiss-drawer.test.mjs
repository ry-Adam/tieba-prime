// 在 apps/web 下执行：node --test src/tests/deeplink-dismiss-drawer.test.mjs
// 复现：手机端停在“个人档案（分析）”全屏抽屉里，从浏览器选「贴吧 Prime」打开帖子深链热启动，
// 帖子标签虽已打开但被整屏抽屉压住，用户看到还是原档案页。深链跳转必须先把浮层抽屉收起。
import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';
import { beforeEach, test } from 'node:test';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import { build } from 'vite';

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
      export { openMobileDeepLink, openDeepLink, openNotification } from '$lib/actions';
      export { openTiebaLink } from '$lib/stores/deeplink.svelte';
    `,
  }],
  build: {
    write: false, target: 'esnext',
    rollupOptions: { input: 'test-entry', preserveEntrySignatures: 'strict' },
  },
});

globalThis.window = Object.assign(new EventTarget(), { innerWidth: 390, innerHeight: 844 });
// 与 mobile-back.test.mjs 相同，只在需要时补最小 document，供事件/可见性检查使用
globalThis.document = Object.assign(new EventTarget(), { visibilityState: 'visible' });
const { workspace, ui, openMobileDeepLink, openDeepLink, openNotification, openTiebaLink } =
  await import('data:text/javascript;base64,' + Buffer.from(output[0].code).toString('base64'));

function resetMobile() {
  ui.endSession();
  workspace.reset();
  ui.width = 390;
  window.__tiebaPrimeNativeBack = true;
}

beforeEach(resetMobile);

test('手机端停在档案全屏抽屉时，浏览器/系统热启动帖子深链会切到目标帖子', () => {
  workspace.openThread({ tid: 111 });
  ui.openProfile('tb.1.someone', { initialTab: 'analysis' });
  assert.equal(ui.profileQuery, 'tb.1.someone');
  assert.equal(ui.drawerOpen, true);

  // 网页“App内查看”经系统「打开方式」选贴吧 Prime 后进来的官方 scheme
  const objParam2 = encodeURIComponent(JSON.stringify({ tid: 1132 }));
  openMobileDeepLink(`com.baidu.tieba://unidispatch/pb?obj_param2=${objParam2}`);

  assert.equal(ui.profileQuery, null, '全屏档案抽屉必须让出位置');
  assert.equal(ui.assistantOpen, false);
  assert.equal(workspace.activeId, 'thread:1132');
});

test('手机端在助手抽屉里点帖子/贴吧/网页深链时收起抽屉；打开用户档案则保留抽屉', () => {
  workspace.switchRootTab('home');
  ui.askAssistant('查一下');
  openDeepLink('thread', { tid: 222, fid: 7 });
  assert.equal(ui.assistantOpen, false);
  assert.equal(workspace.activeId, 'thread:222');

  ui.askAssistant('再查一下');
  openDeepLink('forum', { fid: 7, fname: '贴吧A' });
  assert.equal(ui.assistantOpen, false);
  assert.equal(workspace.activeId, 'forum:7');

  ui.askAssistant('看看这个人');
  openDeepLink('user', { portrait: 'tb.1.target' });
  assert.equal(ui.profileQuery, 'tb.1.target', '打开用户档案本身不应收起抽屉');
  assert.equal(ui.drawerOpen, true);
});

test('通知点击携带的帖子/待审箱深链同样收起手机端抽屉', () => {
  workspace.openThread({ tid: 111 });
  ui.askAssistant('在吗');
  openNotification({ kind: 'thread', tid: 333 });
  assert.equal(ui.assistantOpen, false);
  assert.equal(workspace.activeId, 'thread:333');

  ui.openProfile('tb.1.someone');
  openNotification({ kind: 'inbox' });
  assert.equal(ui.profileQuery, null);
  assert.equal(workspace.activeId, 'page:inbox');
});

test('tiebaprime:// 与正文深链路由都会收起抽屉，但目标为用户主页时保持打开', async () => {
  ui.openProfile('tb.1.someone');
  openMobileDeepLink('tiebaprime://open?kind=thread&tid=444');
  assert.equal(ui.profileQuery, null);
  assert.equal(workspace.activeId, 'thread:444');

  ui.askAssistant('停一下');
  await openTiebaLink('https://tieba.baidu.com/home/main?id=tb.1.other');
  assert.equal(ui.profileQuery, 'tb.1.other');
  assert.equal(ui.assistantOpen, false);
});

test('手机端在档案/助手全屏抽屉里点正文帖子链接（RichText/MarkdownText 路径）也会收起抽屉', async () => {
  ui.openProfile('tb.1.someone');
  await openTiebaLink('https://tieba.baidu.com/p/666?pid=777');
  assert.equal(ui.profileQuery, null);
  assert.equal(workspace.activeId, 'thread:666');
  assert.equal(workspace.active?.pid, 777);

  ui.askAssistant('看看链接');
  await openTiebaLink('https://tieba.baidu.com/f?kw=%E6%91%84%E5%BD%B1');
  assert.equal(ui.assistantOpen, false);
  assert.match(workspace.activeId, /^forum:/);
});

test('宽屏停靠模式下抽屉与工作区并排，跳转不收起已固定的抽屉', () => {
  ui.width = 1440;
  workspace.openThread({ tid: 111 });
  ui.askAssistant('并排看');
  openDeepLink('thread', { tid: 555 });
  assert.equal(ui.assistantOpen, true);
  assert.equal(workspace.activeId, 'thread:555');
});
