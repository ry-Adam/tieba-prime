import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const webRoot = path.resolve(__dirname, '..');

function read(rel) {
  return fs.readFileSync(path.join(webRoot, rel), 'utf8');
}

test('private-messages helpers exist and enforce race-free peer switching', () => {
  const src = read('lib/utils/private-messages.ts');
  assert.match(src, /export function shouldApplyPrivateMessageResult/);
  assert.match(src, /state\.activePeerUid === token\.targetUid/);
  assert.match(src, /state\.latestSeq === token\.seq/);
  assert.match(src, /export function resolvePrivateMessageKind/);
  assert.match(src, /export function privateMessageImageUrls/);
  assert.match(src, /export function privateMessageAspectStyle/);
  assert.match(src, /export function privateMessageSummary/);
  assert.match(src, /export function privateMessageCacheKey/);
});

test('PrivateMessagesPane clears or swaps cache immediately when switching contacts', () => {
  const src = read('lib/components/messages/PrivateMessagesPane.svelte');
  assert.doesNotMatch(src, /\{@html\b/);
  assert.match(src, /const switching = (?:prevUid|activePeerUid) !== contact\.uid/);
  assert.match(src, /msgSeq \+= 1;/);
  assert.match(src, /messageCache\.get\(privateMessageCacheKey\(accountId, contact\.uid\)\)/);
  assert.match(src, /messages = \[\];/);
  assert.match(src, /shouldApplyPrivateMessageResult/);
  assert.match(src, /PrivateMessageMediaBubble/);
  assert.match(src, /RichText/);
  assert.match(src, /pm-system-pill/);
});

test('PrivateMessageMediaBubble uses safe proxy, lightbox, and zero {@html}', () => {
  const src = read('lib/components/messages/PrivateMessageMediaBubble.svelte');
  assert.doesNotMatch(src, /\{@html\b/);
  assert.match(src, /noticeImageProxyUrl/);
  assert.match(src, /ui\.lightbox =/);
  assert.match(src, /pm-image-fallback/);
  assert.match(src, /pm-media-sticker/);
  assert.match(src, /pm-media-share/);
  assert.match(src, /pm-media-voice/);
  assert.match(src, /pm-media-video/);
  assert.match(src, /pm-media-unknown/);
  assert.match(src, /safeHttpUrl/);
});
