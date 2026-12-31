// 在 apps/web 下执行：node --test src/tests/unfollowed-forum-entry.test.mjs
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

import {
  forumTabKey,
  matchForumByExactName,
  normalizeForumLookupName,
  resolveForumOpenTarget,
} from '../lib/utils/forum-tab.ts';

const ROOT = fileURLToPath(new URL('..', import.meta.url));
const readSrc = (rel) => readFileSync(join(ROOT, rel), 'utf8');

test('forumTabKey normalizes fid=0 forums by name without colliding on forum:0', () => {
  assert.equal(forumTabKey(71, '摄影'), 'forum:71');
  assert.equal(forumTabKey(0, '摄影'), 'forum:name:摄影');
  assert.equal(forumTabKey(0, ' 摄影吧 '), 'forum:name:摄影');
  assert.equal(forumTabKey(0, 'NBA吧'), 'forum:name:nba');
  assert.notEqual(forumTabKey(0, '摄影'), forumTabKey(0, '显卡'));
  assert.equal(normalizeForumLookupName('  机械键盘吧 '), '机械键盘');
  assert.equal(forumTabKey(0, ''), 'forum:0');
});

test('matchForumByExactName matches ignoring trailing 吧 and case', () => {
  const list = [
    { fid: 0, fname: '摄影' },
    { fid: 71, fname: '摄影' },
    { fid: 46, fname: 'nba' },
  ];
  assert.equal(matchForumByExactName(list, '摄影吧')?.fid, 71);
  assert.equal(matchForumByExactName(list, 'NBA')?.fid, 46);
  assert.equal(matchForumByExactName(list, '不存在'), undefined);
});

test('resolveForumOpenTarget resolves local, remote exact match, or fid=0 fallback without BindForumDialog', async () => {
  let searched = 0;
  const local = [{ fid: 46, fname: 'nba' }];

  const hitLocal = await resolveForumOpenTarget('NBA吧', local, async () => {
    searched += 1;
    return { items: [] };
  });
  assert.deepEqual(hitLocal, { fid: 46, fname: 'nba', matched: { fid: 46, fname: 'nba' } });
  assert.equal(searched, 0);

  const hitRemote = await resolveForumOpenTarget('摄影吧', local, async (q) => {
    searched += 1;
    assert.equal(q, '摄影');
    return { items: [{ fid: 71, fname: '摄影' }] };
  });
  assert.deepEqual(hitRemote, { fid: 71, fname: '摄影', matched: { fid: 71, fname: '摄影' } });
  assert.equal(searched, 1);

  const fallbackEmpty = await resolveForumOpenTarget('冷门小众吧', local, async () => ({
    items: [{ fid: 999, fname: '冷门小众讨论' }],
  }));
  assert.deepEqual(fallbackEmpty, { fid: 0, fname: '冷门小众' });

  const fallbackError = await resolveForumOpenTarget('摄影', local, async () => {
    throw new Error('network error');
  });
  assert.deepEqual(fallbackError, { fid: 0, fname: '摄影' });
});

test('unfollowed forum entry points open read-only instead of forcing ui.bindingForum', () => {
  const actions = readSrc('lib/actions.ts');
  assert.match(actions, /resolveForumOpenTarget/);
  assert.doesNotMatch(actions, /ui\.bindingForum\s*=/);

  const deeplink = readSrc('lib/stores/deeplink.svelte.ts');
  assert.match(deeplink, /workspace\.openForum\(0,\s*kw/);
  assert.doesNotMatch(deeplink, /ui\.bindingForum\s*=/);

  const pmBubble = readSrc('lib/components/messages/PrivateMessageMediaBubble.svelte');
  assert.match(pmBubble, /openForumByName\(media\.forum_name\)/);

  const workspace = readSrc('lib/stores/workspace.svelte.ts');
  assert.match(workspace, /forumTabKey\(normFid,\s*cleanFname\)/);
  assert.match(workspace, /resolveForumTabFid\(/);

  const dataStore = readSrc('lib/stores/data.svelte.ts');
  assert.match(dataStore, /verified\.bawu_role !== 'none'/);
});
