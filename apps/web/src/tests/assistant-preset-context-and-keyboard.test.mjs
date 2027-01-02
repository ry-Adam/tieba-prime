import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const read = (rel) => fs.readFileSync(path.join(root, rel), 'utf8');

const composer = read('src/lib/components/assistant/AssistantComposer.svelte');
const panel = read('src/lib/components/assistant/AssistantRpPanel.svelte');
const drawer = read('src/lib/components/assistant/AssistantDrawer.svelte');
const api = read('src/lib/api/assistant-rp.ts');
const settings = read('src/lib/components/settings/AssistantSection.svelte');

test('composer drops the reply-length capsule and reports textarea focus', () => {
  assert.doesNotMatch(composer, /REPLY_LENGTH_OPTIONS|setReplyLength|replyLength|assistant-reply-length|短聊|详聊/);
  assert.match(composer, /onFocusInput\?: \(\) => void;/);
  assert.match(composer, /<textarea[\s\S]*?onfocus=\{\(\) => onFocusInput\?\.\(\)\}[\s\S]*?<\/textarea>/);
});

test('preset API types carry max_context and reply_length', () => {
  assert.match(api, /interface RpSamplerSettings \{[^}]*max_context\?: number \| null;/);
  assert.match(api, /interface RpPreset \{[^}]*reply_length\?: AssistantReplyLength \| null;/);
  assert.match(api, /interface RpPromptPreview \{[^}]*max_context\?: number \| null;/);
});

test('preset editor exposes max_context and max_tokens as positive integer fields', () => {
  assert.match(panel, /\{ key: 'max_context', label: '上下文长度', step: '1024', placeholder: '默认' \}/);
  assert.match(panel, /\{ key: 'max_tokens', label: '最大回复', step: '64', placeholder: '默认' \}/);
  assert.match(panel, /key === 'max_context' \|\| key === 'max_tokens'/);
  assert.match(panel, /num >= 1 \? Math\.floor\(num\) : null/);
});

test('preset editor overrides reply length and saves selects immediately', () => {
  assert.match(panel, /<Field label="回复篇幅">/);
  assert.match(panel, /跟随全局（当前：/);
  for (const pair of [/short: '短聊'/, /balanced: '适中'/, /detailed: '详聊'/]) assert.match(panel, pair);
  assert.match(panel, /presetDraft\.reply_length = \(v \|\| null\)[^\n]*\n\s*void savePresetDraft\(true\);/);
  assert.match(panel, /presetDraft\.thinking_display = String\(v\);\n\s*void savePresetDraft\(true\);/);
});

test('saving a preset discards the stale prompt preview and the budget bar is guarded', () => {
  assert.match(panel, /async function savePresetDraft[\s\S]*?assistantRp\.invalidatePreview\(\);[\s\S]*?return true;/);
  assert.match(panel, /Number\.isFinite\(maxContext\) && maxContext > 0/);
});

test('global reply length setting points to per-preset override', () => {
  assert.match(settings, /data-testid="settings-reply-length"/);
  assert.match(settings, /可在助手的「预设」中按预设单独覆盖/);
  assert.doesNotMatch(settings, /输入框上方/);
});

test('drawer keeps the chat anchored while the soft keyboard shrinks the viewport', () => {
  assert.match(drawer, /new ResizeObserver\(handleScrollerResize\)/);
  assert.match(drawer, /visualViewport/);
  assert.match(drawer, /addEventListener\('resize', scheduleScrollerResize\)/);
  assert.match(drawer, /removeEventListener\('resize', scheduleScrollerResize\)/);
  assert.match(drawer, /void ui\.imeInset;/);
  assert.match(drawer, /Date\.now\(\) >= suppressUnstickUntil\) stick = atBottom/);
  assert.match(drawer, /focusPinUntil = Date\.now\(\) \+ 650/);
  assert.match(drawer, /\[140, 320\]/);
  assert.match(drawer, /onFocusInput=\{handleComposerFocus\}/);
});
