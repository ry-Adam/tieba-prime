// 在 apps/web 下执行：node --test src/tests/assistant-markdown.test.mjs
import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

import {
  groupListItems,
  isNowrapCell,
  parseInline,
  parseMarkdown,
  safeHref,
} from '../lib/components/assistant/markdownParser.ts';
import {
  cleanStepSummary,
  formatDurationMs,
  humanToolLabel,
  humanizeErrorText,
  normalizeStepStatus,
} from '../lib/components/assistant/toolLabels.ts';

const root = fileURLToPath(new URL('../..', import.meta.url));
const assistantDir = join(root, 'src/lib/components/assistant');

test('解析 H1-H4 标题与行内粗体/斜体/删除线/代码', () => {
  const md = [
    '# 主标题',
    '## 二级标题',
    '### 三级标题',
    '#### 四级标题',
    '',
    '普通文本 **加粗** *斜体* ~~删除~~ `行内代码`',
  ].join('\n');

  const blocks = parseMarkdown(md);
  assert.equal(blocks.length, 5);
  assert.deepEqual(
    blocks.slice(0, 4).map((b) => (b.kind === 'heading' ? b.level : 0)),
    [1, 2, 3, 4],
  );

  const para = blocks[4];
  assert.equal(para.kind, 'paragraph');
  const runs = para.lines[0];
  assert.ok(runs.some((r) => r.kind === 'bold'));
  assert.ok(runs.some((r) => r.kind === 'italic'));
  assert.ok(runs.some((r) => r.kind === 'strike'));
  assert.ok(runs.some((r) => r.kind === 'code' && r.text === '行内代码'));
});

test('解析 GFM 表格、对齐方式、转义竖线与不换行启发式', () => {
  const md = [
    '| 用户 | 等级 | 贴吧 | 说明 |',
    '| :--- | :---: | ---: | --- |',
    '| 小明 | Lv.12 | 98 | 含\\|竖线说明 |',
    '| 小红 | 2026-12-30 | 3条 | 正常 |',
  ].join('\n');

  const blocks = parseMarkdown(md);
  assert.equal(blocks.length, 1);
  assert.equal(blocks[0].kind, 'table');
  assert.deepEqual(blocks[0].alignments, ['left', 'center', 'right', 'left']);
  assert.equal(blocks[0].headers.length, 4);
  assert.equal(blocks[0].rows.length, 2);
  assert.equal(blocks[0].rows[0][3][0].text, '含|竖线说明');

  assert.equal(isNowrapCell('Lv.12'), true);
  assert.equal(isNowrapCell('2026-12-30'), true);
  assert.equal(isNowrapCell('这是一段很长的中文描述内容需要自动换行'), false);
});

test('解析围栏代码块（含语言标签与流式未闭合兜底）', () => {
  const md = '```sql\nSELECT * FROM posts;\n```\n\n~~~txt\n流式输出尚未闭合';
  const blocks = parseMarkdown(md);
  assert.equal(blocks.length, 2);
  assert.deepEqual(blocks[0], {
    kind: 'code',
    lang: 'sql',
    code: 'SELECT * FROM posts;',
  });
  assert.deepEqual(blocks[1], {
    kind: 'code',
    lang: 'txt',
    code: '流式输出尚未闭合',
  });
});

test('解析引用块、分隔线与嵌套有序/无序列表', () => {
  const md = [
    '> 第一行引用',
    '> 第二行引用',
    '',
    '---',
    '',
    '- 顶层一',
    '  - 子项 A',
    '  - 子项 B',
    '- 顶层二',
    '',
    '1. 第一步',
    '2. 第二步',
  ].join('\n');

  const blocks = parseMarkdown(md);
  assert.equal(blocks[0].kind, 'blockquote');
  assert.equal(blocks[0].lines.length, 2);
  assert.equal(blocks[1].kind, 'hr');
  assert.equal(blocks[2].kind, 'list');
  assert.equal(blocks[2].ordered, false);
  const grouped = groupListItems(blocks[2].items);
  assert.equal(grouped.length, 2);
  assert.equal(grouped[0].children.length, 2);
  assert.equal(blocks[3].kind, 'list');
  assert.equal(blocks[3].ordered, true);
  assert.equal(blocks[3].items.length, 2);
});

test('严格校验链接协议，拦截 javascript:/data:/vbscript:', () => {
  assert.equal(safeHref('https://tieba.baidu.com/p/12345'), 'https://tieba.baidu.com/p/12345');
  assert.equal(safeHref('http://example.com/a'), 'http://example.com/a');
  assert.equal(safeHref('javascript:alert(1)'), null);
  assert.equal(safeHref('JAVASCRIPT:void(0)'), null);
  assert.equal(safeHref('data:text/html,<script>alert(1)</script>'), null);
  assert.equal(safeHref('vbscript:msgbox(1)'), null);

  const runs = parseInline('[安全链接](https://tieba.baidu.com) 与 [危险链接](javascript:alert(1))');
  const links = runs.filter((r) => r.kind === 'link');
  assert.equal(links.length, 1);
  assert.equal(links[0].href, 'https://tieba.baidu.com/');
  assert.ok(runs.some((r) => r.kind === 'text' && r.text.includes('危险链接')));
});

test('工作流工具名自然中文映射与耗时/摘要清洗', () => {
  assert.equal(humanToolLabel('get_thread_posts', ''), '查看帖子楼层');
  assert.equal(humanToolLabel('get_thread_posts', 'get_thread_posts'), '查看帖子楼层');
  assert.equal(humanToolLabel('inspect_images', 'inspect_images'), '查看图片内容');
  assert.equal(humanToolLabel('ban_user', 'ban_user'), '封禁用户');
  assert.equal(humanToolLabel('create_loop_ban', 'create_loop_ban'), '创建循环封禁');
  assert.equal(humanToolLabel('list_rules', '查看本吧规则'), '查看本吧规则');
  assert.equal(humanToolLabel('unknown_raw_tool', 'unknown_raw_tool'), '查询贴吧数据');
  const friendlyError = humanizeErrorText('工具「get_forum_threads」不支持参数「fid」');
  assert.equal(friendlyError, '步骤「读取本吧帖子列表」不支持参数「贴吧编号」');
  const multiError = humanizeErrorText('inspect_images 失败：get_forum_threads 超时');
  assert.ok(!multiError.includes('inspect_images') && !multiError.includes('get_forum_threads'));
  assert.ok(multiError.includes('查看图片内容') && multiError.includes('读取本吧帖子列表'));

  assert.equal(formatDurationMs(85), '85ms');
  assert.equal(formatDurationMs(1240), '1.2s');
  assert.equal(formatDurationMs(0), '');
  assert.equal(formatDurationMs(null), '');

  assert.equal(normalizeStepStatus({ status: 'running' }), 'running');
  assert.equal(normalizeStepStatus({ status: 'confirm' }), 'confirm');
  assert.equal(normalizeStepStatus({ status: 'error' }), 'error');
  assert.equal(normalizeStepStatus({ ok: false }), 'error');
  assert.equal(normalizeStepStatus({ ok: true }), 'done');

  const cleaned = cleanStepSummary('{"fid": 123, "query": "广告", "limit": 20}');
  assert.ok(!cleaned.includes('{') && !cleaned.includes('}'));
  assert.ok(cleaned.includes('广告'));
});

test('静态规范审计：助手目录零 {@html}、零原生弹窗、零外部代号与技术黑话', () => {
  const files = readdirSync(assistantDir).filter((f) => f.endsWith('.svelte') || f.endsWith('.ts'));
  assert.ok(files.length >= 6);

  const forbiddenTerms = [
    'SillyTavern',
    'TauriTavern',
    '扣号云仓',
    'Prompt Manager',
    'Lorebook',
    'World Info',
    'WebContentsView',
    'Confirm Token',
    'Token 桶',
  ];

  for (const file of files) {
    const src = readFileSync(join(assistantDir, file), 'utf8');
    assert.ok(!src.includes('{@html'), `${file} 不允许使用 {@html}`);
    assert.ok(
      !/\bwindow\.(alert|confirm|prompt)\b/.test(src),
      `${file} 不允许调用浏览器原生弹窗`,
    );
    for (const term of forbiddenTerms) {
      assert.ok(!src.includes(term), `${file} 不允许出现禁用术语：${term}`);
    }
  }
});
