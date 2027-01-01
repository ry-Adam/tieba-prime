// 在 apps/web 下执行：node --test src/tests/rp-ui-helpers.test.mjs
import assert from 'node:assert/strict';
import test from 'node:test';
import {
  applyAiDisplayCleaners,
  scopeRpCleaners,
  arrayBufferToBase64,
  clampPermissionPolicy,
  countPresetPermissionOverrides,
  effectiveGlobalPolicy,
  effectivePresetPermissions,
  filterLoreEntries,
  filterSearchableOptions,
  formatCleanerStage,
  formatLorePosition,
  formatSecondaryLogic,
  fuzzyModeLabel,
  isPresetOptionAllowedByGlobal,
  paginateLoreEntries,
  parseImportJsonText,
  policyRank,
  presetContextEnabled,
  presetRpBuilderEnabled,
  presetToolsEnabled,
  presetWebSearchEnabled,
  readImportFile,
  RP_WRITE_PERMISSION_DOMAINS,
  sanitizeExportFilename,
  STEP_MARKER_META,
  stepMarkerBadge,
  triggeredLoreBadge,
} from '../lib/components/ai/rp-display.ts';

test('applyAiDisplayCleaners: applies enabled ai_display regex & plain rules in order', () => {
  const cleaners = [
    {
      enabled: true,
      stage: 'ai_display',
      pattern: 'world',
      replacement: 'Tieba',
      is_regex: false,
      order: 2,
    },
    {
      enabled: true,
      stage: 'ai_display',
      pattern: '\\[think\\][\\s\\S]*?\\[/think\\]',
      replacement: '',
      is_regex: true,
      order: 1,
    },
    {
      enabled: false,
      stage: 'ai_display',
      pattern: 'Hello',
      replacement: 'BLOCKED',
      is_regex: false,
      order: 0,
    },
    {
      enabled: true,
      stage: 'prompt_only',
      pattern: 'Hello',
      replacement: 'WRONG_STAGE',
      is_regex: false,
      order: 0,
    },
  ];
  const out = applyAiDisplayCleaners('[think]secret[/think]Hello world!', cleaners);
  assert.equal(out, 'Hello Tieba!');
});

test('applyAiDisplayCleaners: survives malformed regex and respects depth range', () => {
  const cleaners = [
    {
      enabled: true,
      stage: 'ai_display',
      pattern: '(unclosed[regex',
      replacement: 'X',
      is_regex: true,
      order: 1,
    },
    {
      enabled: true,
      stage: 'ai_display',
      pattern: 'old',
      replacement: 'new',
      is_regex: false,
      order: 2,
      min_depth: 1,
      max_depth: 3,
    },
  ];
  assert.equal(applyAiDisplayCleaners('old text', cleaners, { depth: 0 }), 'old text');
  assert.equal(applyAiDisplayCleaners('old text', cleaners, { depth: 2 }), 'new text');
  assert.equal(applyAiDisplayCleaners('old text', cleaners, { depth: 5 }), 'old text');
});

test('applyAiDisplayCleaners: plain replacement does not interpret $& special syntax', () => {
  const cleaners = [
    {
      enabled: true,
      stage: 'ai_display',
      pattern: 'TOKEN',
      replacement: '$& literal',
      is_regex: false,
    },
  ];
  assert.equal(applyAiDisplayCleaners('a TOKEN b', cleaners), 'a $& literal b');
});

test('presetToolsEnabled / presetContextEnabled: handles ON, OFF, and missing marker', () => {
  assert.equal(presetToolsEnabled(null), true);
  assert.equal(presetToolsEnabled({ steps: [] }), true);
  assert.equal(
    presetToolsEnabled({ steps: [{ enabled: true, marker: 'chatHistory' }] }),
    true,
  );
  assert.equal(
    presetToolsEnabled({ steps: [{ enabled: true, marker: 'tiebaTools' }] }),
    true,
  );
  assert.equal(
    presetToolsEnabled({ steps: [{ enabled: false, marker: 'tiebaTools' }] }),
    false,
  );
  assert.equal(
    presetContextEnabled({ steps: [{ enabled: false, marker: 'tiebaContext' }] }),
    false,
  );
  assert.equal(
    presetContextEnabled({ steps: [{ enabled: true, marker: 'tiebaContext' }] }),
    true,
  );
});

test('label helpers: positions, secondary logic, cleaner stage, marker badges', () => {
  assert.equal(formatLorePosition('before_char'), '角色前');
  assert.equal(formatLorePosition('after_char'), '角色后');
  assert.equal(formatLorePosition('an_top'), '附注前');
  assert.equal(formatLorePosition('an_bottom'), '附注后');
  assert.equal(formatLorePosition('at_depth', 0, 'system'), '@D0·系统');
  assert.equal(formatLorePosition('at_depth', 0, 'assistant'), '@D0·助手');
  assert.equal(formatLorePosition('at_depth', 2, 'user'), '@D2·用户');
  assert.equal(formatLorePosition('at_depth', 3), '@D3·系统');
  assert.equal(formatLorePosition('at_depth', null), '@D4·系统');
  assert.equal(formatSecondaryLogic('and_any'), '任一');
  assert.equal(formatSecondaryLogic('and_all'), '全部');
  assert.equal(formatSecondaryLogic('not_any'), '均不含');
  assert.equal(formatSecondaryLogic('not_all'), '不全含');
  assert.equal(formatCleanerStage('ai_display'), '仅显示');
  assert.equal(formatCleanerStage('prompt_only'), '提示词');
  assert.equal(formatCleanerStage('user_input'), '用户输入');
  assert.equal(formatCleanerStage('pre_match'), '匹配前');
  assert.equal(formatCleanerStage('post_model'), '模型后');
  assert.equal(stepMarkerBadge('tiebaTools'), '🔧 工具');
  assert.equal(stepMarkerBadge('tiebaContext'), '📌 贴吧');
  assert.equal(stepMarkerBadge('rpBuilder'), '✨ 角色工坊');
  assert.equal(STEP_MARKER_META.rpBuilder.description, '角色卡与世界书创作工具');
  assert.equal(stepMarkerBadge('webSearch'), '🌐 联网搜索');
  assert.equal(stepMarkerBadge(null), null);
});

test('presetRpBuilderEnabled: defaults false when missing, respects enabled flag', () => {
  assert.equal(presetRpBuilderEnabled(null), false);
  assert.equal(presetRpBuilderEnabled({ steps: [] }), false);
  assert.equal(presetRpBuilderEnabled({ steps: [{ enabled: true, marker: 'tiebaTools' }] }), false);
  assert.equal(presetRpBuilderEnabled({ steps: [{ enabled: false, marker: 'rpBuilder' }] }), false);
  assert.equal(presetRpBuilderEnabled({ steps: [{ enabled: true, marker: 'rpBuilder' }] }), true);
});

test('presetWebSearchEnabled: defaults false when missing, respects enabled flag', () => {
  assert.equal(presetWebSearchEnabled(null), false);
  assert.equal(presetWebSearchEnabled({ steps: [] }), false);
  assert.equal(presetWebSearchEnabled({ steps: [{ enabled: true, marker: 'tiebaTools' }] }), false);
  assert.equal(presetWebSearchEnabled({ steps: [{ enabled: false, marker: 'webSearch' }] }), false);
  assert.equal(presetWebSearchEnabled({ steps: [{ enabled: true, marker: 'webSearch' }] }), true);
});

test('permission clamping: never escalates above global policy', () => {
  assert.equal(policyRank('direct'), 0);
  assert.equal(policyRank('confirm'), 1);
  assert.equal(policyRank('disabled'), 2);

  // Disabled global blocks looser overrides
  assert.equal(clampPermissionPolicy('disabled', 'direct'), 'disabled');
  assert.equal(clampPermissionPolicy('disabled', 'confirm'), 'disabled');
  assert.equal(clampPermissionPolicy('disabled', 'disabled'), 'disabled');
  assert.equal(clampPermissionPolicy('disabled', null), 'disabled');

  // Confirm global blocks direct, allows disabled
  assert.equal(clampPermissionPolicy('confirm', 'direct'), 'confirm');
  assert.equal(clampPermissionPolicy('confirm', 'confirm'), 'confirm');
  assert.equal(clampPermissionPolicy('confirm', 'disabled'), 'disabled');
  assert.equal(clampPermissionPolicy('confirm', undefined), 'confirm');

  // Direct global allows tightening
  assert.equal(clampPermissionPolicy('direct', 'direct'), 'direct');
  assert.equal(clampPermissionPolicy('direct', 'confirm'), 'confirm');
  assert.equal(clampPermissionPolicy('direct', 'disabled'), 'disabled');

  // UI option allowance check
  assert.equal(isPresetOptionAllowedByGlobal('disabled', 'direct'), false);
  assert.equal(isPresetOptionAllowedByGlobal('disabled', 'confirm'), false);
  assert.equal(isPresetOptionAllowedByGlobal('disabled', 'disabled'), true);
  assert.equal(isPresetOptionAllowedByGlobal('confirm', 'direct'), false);
  assert.equal(isPresetOptionAllowedByGlobal('confirm', 'confirm'), true);
  assert.equal(isPresetOptionAllowedByGlobal('confirm', 'disabled'), true);
  assert.equal(isPresetOptionAllowedByGlobal('direct', 'direct'), true);
});

test('effectivePresetPermissions: read_only_lock forces all 5 write domains disabled while keeping read domains clampable', () => {
  const lockedGlobal = {
    read_only_lock: true,
    browse_read: 'direct',
    local_annotation: 'direct',
    moderation_write: 'confirm',
    loop_ban_write: 'direct',
    rule_management: 'confirm',
    notification_config: 'direct',
    embedded_browser: 'confirm',
  };

  for (const domain of RP_WRITE_PERMISSION_DOMAINS) {
    assert.equal(effectiveGlobalPolicy(lockedGlobal, domain), 'disabled');
  }
  assert.equal(effectiveGlobalPolicy(lockedGlobal, 'browse_read'), 'direct');
  assert.equal(effectiveGlobalPolicy(lockedGlobal, 'embedded_browser'), 'confirm');

  const override = {
    browse_read: 'confirm',
    embedded_browser: 'direct', // attempts to escalate above confirm
    local_annotation: 'direct',
    moderation_write: 'direct',
    loop_ban_write: 'confirm',
    rule_management: 'direct',
    notification_config: 'confirm',
  };
  assert.equal(countPresetPermissionOverrides(override), 7);
  assert.equal(countPresetPermissionOverrides({ browse_read: null, local_annotation: undefined }), 0);

  const effective = effectivePresetPermissions(lockedGlobal, override);
  assert.equal(effective.read_only_lock, true);
  assert.equal(effective.browse_read, 'confirm'); // tightened
  assert.equal(effective.embedded_browser, 'confirm'); // clamped, not escalated
  assert.equal(effective.local_annotation, 'disabled');
  assert.equal(effective.moderation_write, 'disabled');
  assert.equal(effective.loop_ban_write, 'disabled');
  assert.equal(effective.rule_management, 'disabled');
  assert.equal(effective.notification_config, 'disabled');
});

test('import/export helpers: JSON, PNG magic check, base64, safe filenames', async () => {
  assert.deepEqual(parseImportJsonText('  {"ok":true} '), { ok: true });
  assert.throws(() => parseImportJsonText('   '), /空/);
  assert.equal(sanitizeExportFilename('测试/角色:卡*?.json'), '测试_角色_卡_.json');
  assert.equal(sanitizeExportFilename('preset name'), 'preset_name.json');

  const pngBytes = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 1, 2, 3]);
  const pngFile = new File([pngBytes], 'card.png', { type: 'image/png' });
  const parsedPng = await readImportFile(pngFile, { allowPng: true });
  assert.equal(parsedPng.kind, 'png');
  assert.equal(parsedPng.png_base64, arrayBufferToBase64(pngBytes.buffer));

  await assert.rejects(() => readImportFile(pngFile, { allowPng: false }), /JSON/);

  const fakePng = new File([new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8])], 'bad.png', { type: 'image/png' });
  await assert.rejects(() => readImportFile(fakePng, { allowPng: true }), /PNG/);

  const jsonFile = new File(['{"name":"demo"}'], 'demo.json', { type: 'application/json' });
  const parsedJson = await readImportFile(jsonFile, { allowPng: true });
  assert.equal(parsedJson.kind, 'json');
  assert.deepEqual(parsedJson.json, { name: 'demo' });
});

test('triggeredLoreBadge & fuzzyModeLabel: constant, selective, fuzzy_bm25, fuzzy_llm', () => {
  assert.equal(fuzzyModeLabel('off'), '关闭');
  assert.equal(fuzzyModeLabel('local_bm25'), '本地语义');
  assert.equal(fuzzyModeLabel('hybrid_llm'), '模型联想');
  assert.equal(fuzzyModeLabel(undefined), '本地语义');

  assert.deepEqual(triggeredLoreBadge({ mode: 'constant', always_active: true }), {
    dot: '🔵',
    label: '常驻',
    detail: undefined,
  });
  assert.deepEqual(triggeredLoreBadge({ mode: 'sticky' }), {
    dot: '📌',
    label: '粘性延续',
    detail: undefined,
  });
  assert.deepEqual(triggeredLoreBadge({ mode: 'selective', always_active: false }), {
    dot: '🟢',
    label: '关键词',
    detail: undefined,
  });
  assert.deepEqual(triggeredLoreBadge({ mode: 'fuzzy_bm25', score: 0.4231 }), {
    dot: '🟣',
    label: '模糊',
    detail: '0.42',
  });
  assert.deepEqual(
    triggeredLoreBadge({ mode: 'fuzzy_llm', score: 0.85, reason: '隐晦指代' }),
    {
      dot: '🟣',
      label: '模型联想',
      detail: '0.85 · 隐晦指代',
    },
  );
  assert.deepEqual(triggeredLoreBadge({ mode: 'fuzzy_bm25', reason: '语义相近' }), {
    dot: '🟣',
    label: '模糊',
    detail: '语义相近',
  });
  // Legacy fallback without mode
  assert.deepEqual(triggeredLoreBadge({ always_active: true }), {
    dot: '🔵',
    label: '常驻',
    detail: undefined,
  });
  assert.deepEqual(triggeredLoreBadge({ always_active: false }), {
    dot: '🟢',
    label: '关键词',
    detail: undefined,
  });
});

test('filterLoreEntries & paginateLoreEntries: handles 1,200 entries with exact slicing and lamp filters', () => {
  const entries = Array.from({ length: 1200 }, (_, i) => {
    const enabled = i % 10 !== 0; // 120 disabled, 1080 enabled
    const always_active = i % 6 === 0; // 200 total always_active; enabled constant = i%6===0 && i%10!==0 (160)
    return {
      id: `e-${i}`,
      title: i === 777 ? '特殊黑话条目-Omega' : `词条 #${i}`,
      content: i === 512 ? '这段正文包含 HiddenLoreToken 用于检索' : `设定内容 ${i}`,
      primary_keywords: i === 333 ? ['AlphaKey', '别名甲'] : [`kw${i}`],
      secondary_keywords: i === 999 ? ['SecMarker'] : [],
      always_active,
      enabled,
    };
  });

  // Lamp partitioning across all 1,200 items
  const all = filterLoreEntries(entries, '', 'all');
  const constants = filterLoreEntries(entries, '', 'constant');
  const selectives = filterLoreEntries(entries, '', 'selective');
  const disabled = filterLoreEntries(entries, '', 'disabled');
  assert.equal(all.length, 1200);
  assert.equal(disabled.length, 120);
  assert.equal(constants.length, 160);
  assert.equal(selectives.length, 920);
  assert.equal(constants.length + selectives.length + disabled.length, 1200);

  // Case-insensitive search across title / primary_keywords / secondary_keywords / content
  assert.deepEqual(
    filterLoreEntries(entries, 'omega', 'all').map((e) => e.id),
    ['e-777'],
  );
  assert.deepEqual(
    filterLoreEntries(entries, 'alphakey', 'all').map((e) => e.id),
    ['e-333'],
  );
  assert.deepEqual(
    filterLoreEntries(entries, 'secmarker', 'all').map((e) => e.id),
    ['e-999'],
  );
  assert.deepEqual(
    filterLoreEntries(entries, 'hiddenloretoken', 'all').map((e) => e.id),
    ['e-512'],
  );
  assert.equal(filterLoreEntries(entries, 'alphakey', 'disabled').length, 0);

  // Exact pagination math with pageSize = 30
  const p1 = paginateLoreEntries(all, 1, 30);
  assert.equal(p1.total, 1200);
  assert.equal(p1.totalPages, 40);
  assert.equal(p1.page, 1);
  assert.equal(p1.items.length, 30);
  assert.equal(p1.items[0].id, 'e-0');
  assert.equal(p1.items[29].id, 'e-29');

  const p40 = paginateLoreEntries(all, 40, 30);
  assert.equal(p40.page, 40);
  assert.equal(p40.items.length, 30);
  assert.equal(p40.items[0].id, 'e-1170');
  assert.equal(p40.items[29].id, 'e-1199');

  // Clamping out-of-range page numbers & empty result
  assert.equal(paginateLoreEntries(all, 999, 30).page, 40);
  assert.equal(paginateLoreEntries(all, -5, 30).page, 1);
  assert.deepEqual(paginateLoreEntries([], 2, 30), {
    items: [],
    page: 1,
    totalPages: 1,
    total: 0,
  });

  // Partial last page on filtered set (160 / 30 = 6 pages, last has 10)
  const constLast = paginateLoreEntries(constants, 6, 30);
  assert.equal(constLast.totalPages, 6);
  assert.equal(constLast.page, 6);
  assert.equal(constLast.items.length, 10);
});

test('filterSearchableOptions: searches 10,000 character cards and returns a bounded 50-item window', () => {
  const options = Array.from({ length: 10_000 }, (_, i) => ({
    value: `card-${i}`,
    label: `角色 ${i}`,
    subtitle: i % 2 === 0 ? 'Amadeus Lab' : '贴吧',
    badge: i === 9_998 ? '内置' : undefined,
    keywords: i === 9_998 ? ['Makise', '红莉栖'] : [],
  }));
  const start = performance.now();
  const initial = filterSearchableOptions(options, ' ');
  const broad = filterSearchableOptions(options, 'amadeus');
  const exact = filterSearchableOptions(options, ' MAkise　红莉栖 内置 ');
  const elapsed = performance.now() - start;

  assert.deepEqual(initial.items, options.slice(0, 50));
  assert.equal(initial.remaining, 9_950);
  assert.equal(broad.items.length, 50);
  assert.equal(broad.items.at(-1), options[98]);
  assert.equal(broad.remaining, 4_950);
  assert.deepEqual(exact, { items: [options[9_998]], remaining: 0 });
  assert.ok(elapsed < 250, `10,000-option search took ${elapsed.toFixed(1)} ms`);
});

test('scopeRpCleaners: imported card regex stays with its card, global rules always apply', () => {
  const cleaners = [
    { id: 'global', pack_id: null },
    { id: 'card-a-rx', pack_id: 'char-a' },
    { id: 'preset-rx', pack_id: 'preset-x' },
    { id: 'wb-rx', pack_id: 'wb-1' },
  ];
  const ids = (active) => scopeRpCleaners(cleaners, active).map((c) => c.id);
  const preset = { id: 'builtin-default', cleaner_ids: [] };
  assert.deepEqual(ids({ character: { id: 'builtin-assistant' }, preset }), ['global']);
  assert.deepEqual(ids({ character: { id: 'char-b' }, preset }), ['global']);
  assert.deepEqual(ids({ character: { id: 'char-a' }, preset }), ['global', 'card-a-rx']);
  assert.deepEqual(ids({ character: { id: 'char-b', cleaner_ids: ['card-a-rx'] }, preset }), ['global', 'card-a-rx']);
  assert.deepEqual(ids({ character: { id: 'char-b', bound_lore_pack_ids: ['wb-1'] }, preset }), ['global', 'wb-rx']);
  assert.deepEqual(ids({ preset: { id: 'preset-x' }, mountedPackIds: ['wb-1'] }), ['global', 'preset-rx', 'wb-rx']);
});
