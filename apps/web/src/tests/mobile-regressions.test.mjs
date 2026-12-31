import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const read = (rel) => fs.readFileSync(path.join(root, rel), 'utf8');

test('Android WebView downloads route through native mobile.saveFile bridge', () => {
  const bridge = read('src/lib/mobile-bridge.ts');
  assert.match(bridge, /saveFile:\s*\(/);
  assert.match(bridge, /call<MobileSaveFileResult>\('save_file'/);

  const actions = read('src/lib/actions.ts');
  assert.match(actions, /export async function saveBlob\(/);
  assert.match(actions, /mobile\.saveFile\(name,\s*mime,\s*base64\)/);

  const http = read('src/lib/api/http.ts');
  assert.match(http, /if\s*\(mobile\.available\)/);
  assert.match(http, /mobile\.saveFile\(filename,/);

  for (const rel of [
    'src/lib/components/overlays/Lightbox.svelte',
    'src/lib/components/settings/QrLogin.svelte',
    'src/lib/components/browse/ThreadExportModal.svelte',
    'src/lib/components/forum/ForumMoreAdmin.svelte',
  ]) {
    const src = read(rel);
    assert.match(src, /saveBlob/, `${rel} should save via saveBlob`);
  }
});

test('Lightbox copies image links via fallback-safe copyText helper', () => {
  const lightbox = read('src/lib/components/overlays/Lightbox.svelte');
  assert.match(lightbox, /copyText\(current/);
  assert.doesNotMatch(lightbox, /navigator\.clipboard\.writeText/);
});

test('Mobile native login clears cookies for additional accounts and refreshes connection', () => {
  const login = read('src/lib/components/settings/LoginDialog.svelte');
  assert.match(login, /const clearCookies = data\.accounts\.value\.length > 0/);
  assert.match(login, /mobile\.openLogin\(role,\s*clearCookies\)/);
  assert.match(login, /await connection\.resumeCheck\(\)/);
});

test('Mobile notifications forward sound preference and relative static assets are used', () => {
  const app = read('src/App.svelte');
  assert.match(app, /mobile\.notify\(note\.title,\s*note\.body,\s*link,\s*note\.sound\)/);

  for (const rel of [
    'index.html',
    'src/lib/components/shell/MobileBar.svelte',
    'src/lib/components/shell/Topbar.svelte',
    'src/lib/components/shell/Sidebar.svelte',
  ]) {
    const src = read(rel);
    assert.doesNotMatch(src, /(src|href)="\/(favicon\.svg|theme-init\.js)"/, `${rel} must use ./ relative path`);
  }

  const modal = read('src/lib/components/ui/Modal.svelte');
  assert.match(modal, /overscroll-contain/);
});
