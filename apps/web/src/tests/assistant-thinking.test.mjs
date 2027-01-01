import assert from 'node:assert/strict';
import test from 'node:test';
import { parseAssistantThinking, resolveThinkingDisplay } from '../lib/utils/assistant-thinking.ts';

test('截流任意位置切分的开标签与闭标签，正文在完整闭标签后才恢复', () => {
  for (const tag of ['ThInK', 'ThInKiNg', 'ThOuGhT']) {
    const block = `<${tag}>不可见思考</${tag.toLowerCase()}>`;
    for (let split = 0; split <= block.length; split++) {
      let snapshot = `开场${block.slice(0, split)}`;
      const partial = parseAssistantThinking(snapshot, null, true);
      assert.equal(partial.content, '开场', `tag=${tag}, split=${split}`);
      assert.ok('不可见思考'.startsWith(partial.thinking));

      snapshot += `${block.slice(split)}正文`;
      assert.deepEqual(parseAssistantThinking(snapshot, null, true), {
        content: '开场正文',
        thinking: '不可见思考',
      });
    }
  }
});

test('原生思考和标签内思考合并，保留多个标签块之间的正文', () => {
  assert.deepEqual(
    parseAssistantThinking('<think>甲</think>回答<thought>乙</thought>完毕', '原生思考'),
    { content: '回答完毕', thinking: '原生思考\n\n甲乙' },
  );
  assert.deepEqual(parseAssistantThinking('回答', '原生思考', true), {
    content: '回答',
    thinking: '原生思考',
  });
});

test('区分普通尖括号文本和仍可能补全的标签', () => {
  assert.equal(parseAssistantThinking('1 <', null, true).content, '1 ');
  assert.equal(parseAssistantThinking('1 < 2，<thread>', null, true).content, '1 < 2，<thread>');
  assert.equal(parseAssistantThinking('末尾 <').content, '末尾 <');
});

test('历史与中断消息的思考留在独立字段，未完成标签不会进入正文', () => {
  assert.deepEqual(parseAssistantThinking('开场<THinKIng>未完成</th'), {
    content: '开场',
    thinking: '未完成',
  });
  assert.equal(parseAssistantThinking('开场<think').content, '开场');
  assert.equal(parseAssistantThinking('<think>甲<thought>乙</thought>丙</think>回答').content, '回答');
  assert.equal(parseAssistantThinking('<think>甲</thought>乙').content, '');
});

test('预设默认值区分贴吧助手与 RP，全局覆盖三种预设显示方式', () => {
  assert.equal(resolveThinkingDisplay(null, null), 'collapsed');
  assert.equal(resolveThinkingDisplay(null, { id: 'builtin-default' }), 'collapsed');
  assert.equal(resolveThinkingDisplay(null, { id: 'builtin-tieba-pal' }), 'collapsed');
  assert.equal(resolveThinkingDisplay(undefined, { id: 'builtin-kurisu', thinking_display: null }), 'hidden');
  assert.equal(resolveThinkingDisplay('follow_preset', { id: 'custom-rp' }), 'hidden');
  assert.equal(resolveThinkingDisplay('follow_preset', { id: 'custom-rp', thinking_display: 'hide' }), 'hidden');
  assert.equal(resolveThinkingDisplay('unknown', { id: 'custom-rp', thinking_display: 'unknown' }), 'hidden');
  for (const display of ['hidden', 'collapsed', 'expanded']) {
    const preset = { id: 'custom-rp', thinking_display: display };
    assert.equal(resolveThinkingDisplay('follow_preset', preset), display);
    assert.equal(resolveThinkingDisplay('always_hide', preset), 'hidden');
    assert.equal(resolveThinkingDisplay('always_collapse', preset), 'collapsed');
  }
});
