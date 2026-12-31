import assert from 'node:assert/strict';
import test from 'node:test';

import { dedupeConfirmForumEntries, parseBatchTargets } from '../lib/components/assistant/confirmTargets.ts';
import {
  DEFAULT_RELEASES_URL,
  detectClientPlatform,
  formatBytes,
  formatReleaseUrl,
  isActiveUpdateAvailable,
} from '../lib/utils/update.ts';

test('dedupeConfirmForumEntries removes duplicate forum rows when fid and forum_name coexist', () => {
  const result = dedupeConfirmForumEntries([
    { key: 'fid', label: '贴吧', value: '测试吧' },
    { key: 'forum_name', label: '贴吧', value: '测试' },
    { key: 'day', label: '天数', value: '3' },
  ]);

  assert.equal(result.length, 2);
  assert.deepEqual(result[0], { key: 'fid', label: '贴吧', value: '测试吧' });
  assert.deepEqual(result[1], { key: 'day', label: '天数', value: '3' });
});

test('dedupeConfirmForumEntries prefers forum_name normalized with 吧 when fid is numeric', () => {
  const result = dedupeConfirmForumEntries([
    { key: 'fid', label: '贴吧', value: '123456' },
    { key: 'forum_name', label: '贴吧', value: '测试' },
  ]);

  assert.equal(result.length, 1);
  assert.deepEqual(result[0], { key: 'forum_name', label: '贴吧', value: '测试吧' });
});

test('parseBatchTargets prefers portrait or name over raw uid for display', () => {
  const result = parseBatchTargets({
    targets: [
      { uid: '998877', portrait: 'tb.1.example_user' },
      { uid: '112233', name: 'example_user' },
    ],
  });

  assert.equal(result.length, 2);
  assert.equal(result[0].displayName, 'tb.1.example_user');
  assert.equal(result[1].displayName, 'example_user');
});

test('detectClientPlatform detects android, desktop OS, and web', () => {
  assert.equal(detectClientPlatform({ isMobileApp: true, isDesktop: false }), 'android');
  assert.equal(detectClientPlatform({ isMobileApp: false, isDesktop: true, platform: 'Win32' }), 'windows');
  assert.equal(detectClientPlatform({ isMobileApp: false, isDesktop: true, platform: 'MacIntel' }), 'macos');
  assert.equal(detectClientPlatform({ isMobileApp: false, isDesktop: true, platform: 'Linux x86_64' }), 'linux');
  assert.equal(detectClientPlatform({ isMobileApp: false, isDesktop: false, platform: 'Win32' }), 'web');
});

test('isActiveUpdateAvailable respects skipped_version', () => {
  assert.equal(isActiveUpdateAvailable({ has_update: false, latest_version: 'v1.2.0' }, { skipped_version: null }), false);
  assert.equal(isActiveUpdateAvailable({ has_update: true, latest_version: 'v1.2.0' }, { skipped_version: null }), true);
  assert.equal(isActiveUpdateAvailable({ has_update: true, latest_version: 'v1.2.0' }, { skipped_version: 'v1.2.0' }), false);
  assert.equal(isActiveUpdateAvailable({ has_update: true, latest_version: 'v1.3.0' }, { skipped_version: 'v1.2.0' }), true);
});

test('formatBytes and formatReleaseUrl format cleanly', () => {
  assert.equal(formatBytes(0), '0 B');
  assert.equal(formatBytes(1024), '1.0 KB');
  assert.equal(formatBytes(24.8 * 1024 * 1024), '24.8 MB');
  assert.equal(formatReleaseUrl(''), DEFAULT_RELEASES_URL);
  assert.equal(formatReleaseUrl('https://example.com/releases'), 'https://example.com/releases');
});
