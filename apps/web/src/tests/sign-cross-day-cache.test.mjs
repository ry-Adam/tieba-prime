// 在 apps/web 下执行：node --test src/tests/sign-cross-day-cache.test.mjs
// 覆盖“今日未签却误复用昨日签到缓存/日志”的全链路防回归测试。

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import { getBeijingDateKey, sanitizeSignForumsForDate } from '../lib/utils/beijing-date.ts';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const REPO_ROOT = path.resolve(ROOT, '../..');

function readWeb(rel) {
  return fs.readFileSync(path.join(ROOT, rel), 'utf8');
}

function readRepo(rel) {
  return fs.readFileSync(path.join(REPO_ROOT, rel), 'utf8');
}

test('getBeijingDateKey 严格按北京时间 UTC+8 00:00 跨日（不受海外本地时区影响）', () => {
  // 2027-01-01 23:59:59 CST == 2027-01-01 15:59:59 UTC
  assert.equal(getBeijingDateKey(Date.parse('2027-01-01T15:59:59Z')), '2027-01-01');
  // 2027-01-02 00:00:00 CST == 2027-01-01 16:00:00 UTC
  assert.equal(getBeijingDateKey(Date.parse('2027-01-01T16:00:00Z')), '2027-01-02');
  // 德国早晨 07:24 CET == 06:24 UTC == 14:24 CST -> 2027-01-02
  assert.equal(getBeijingDateKey(Date.parse('2027-01-02T06:24:25Z')), '2027-01-02');
});

test('sanitizeSignForumsForDate 同北京自然日保留已签状态，跨日立刻清零所有昨日已签标记', () => {
  const yesterdaySnap = {
    can_use: true,
    msign_step_num: 50,
    svip_is_sign: true,
    today_exp: 88n,
    forums: [
      { fid: 101n, fname: '炉石传说', avatar_url: 'a.jpg', user_level: 11, user_exp: 1000n, is_sign_in: true, cont_sign_num: 30 },
      { fid: 102n, fname: 'dota2', avatar_url: 'b.jpg', user_level: 10, user_exp: 900n, is_sign_in: true, cont_sign_num: 20 },
    ],
  };

  // 同一北京自然日（2027-01-01 23:50 CST -> 23:58 CST）：保留原样
  const sameDay = sanitizeSignForumsForDate(
    yesterdaySnap,
    Date.parse('2027-01-01T15:50:00Z'),
    Date.parse('2027-01-01T15:58:00Z'),
  );
  assert.equal(sameDay.crossedDay, false);
  assert.equal(sameDay.snapshot.svip_is_sign, true);
  assert.equal(sameDay.snapshot.today_exp, 88n);
  assert.equal(sameDay.snapshot.forums.every((f) => f.is_sign_in), true);

  // 跨北京时间零点（2027-01-01 23:50 CST -> 2027-01-02 00:01 CST，仅间隔 11 分钟！）：
  // 必须清零全部 is_sign_in / svip_is_sign / today_exp，但保留贴吧名称与等级用于瞬开骨架
  const nextDay = sanitizeSignForumsForDate(
    yesterdaySnap,
    Date.parse('2027-01-01T15:50:00Z'),
    Date.parse('2027-01-01T16:01:00Z'),
  );
  assert.equal(nextDay.crossedDay, true);
  assert.equal(nextDay.snapshot.svip_is_sign, false);
  assert.equal(nextDay.snapshot.today_exp, 0n);
  assert.equal(nextDay.snapshot.forums.every((f) => f.is_sign_in === false), true);
  assert.equal(nextDay.snapshot.forums[0].fname, '炉石传说');
  assert.equal(nextDay.snapshot.forums[0].user_level, 11);
  // 绝不原地污染输入快照
  assert.equal(yesterdaySnap.forums[0].is_sign_in, true);
});

test('进吧页与今日签到明细调用 api.sign.logs 必须携带北京时间 date 并过滤 sign_date_cst', () => {
  const hub = readWeb('src/lib/components/home/ForumsHubContent.svelte');
  const modal = readWeb('src/lib/components/sign/SignDetailModal.svelte');

  // ForumsHubContent 中所有 api.sign.logs 调用都必须显式传入 date:
  const hubCalls = [...hub.matchAll(/api\.sign\s*\.logs\(\{([^}]+)\}\)/g)];
  assert.equal(hubCalls.length, 2, 'ForumsHubContent 应有 2 处 api.sign.logs 调用（初始化 + 轮询）');
  for (const m of hubCalls) {
    assert.match(m[1], /\bdate\s*:/, `ForumsHubContent 的 api.sign.logs 缺少 date 参数: ${m[0]}`);
  }
  assert.match(hub, /sign_date_cst === todayCst/);
  assert.match(hub, /sign_date_cst === effectiveDate/);
  assert.match(hub, /replace:\s*true/);
  assert.match(hub, /visibilitychange/);

  // SignDetailModal（今日签到明细）必须显式传入 date: todayCst 并按今日过滤
  const modalCalls = [...modal.matchAll(/api\.sign\s*\.logs\(\{([^}]+)\}\)/g)];
  assert.equal(modalCalls.length, 1);
  assert.match(modalCalls[0][1], /\bdate\s*:\s*todayCst\b/);
  assert.match(modal, /item\.sign_date_cst === todayCst/);
});

test('swr-cache / progress / data / ForumView 均具备北京自然日跨日隔离保护', () => {
  const swr = readWeb('src/lib/stores/swr-cache.ts');
  const progress = readWeb('src/lib/stores/progress.svelte.ts');
  const dataStore = readWeb('src/lib/stores/data.svelte.ts');
  const forumView = readWeb('src/lib/views/ForumView.svelte');

  assert.match(swr, /sanitizeSignForumsForDate/);
  assert.match(swr, /getBeijingDateKey\(entry\.at\)\s*!==\s*getBeijingDateKey\(nowMs\)/);

  assert.match(progress, /signDateCst\s*=\s*\$state<string>\(getBeijingDateKey\(\)\)/);
  assert.match(progress, /ensureSignDateCurrent\(/);
  assert.match(progress, /if \(evDate < this\.signDateCst\) return;/);
  assert.match(progress, /if \(item\.sign_date_cst && item\.sign_date_cst !== todayCst\) continue;/);

  assert.match(dataStore, /ensureSignForumsDateCurrent\(/);
  assert.match(dataStore, /api\.getSignForums\(mustRefresh\)/);

  assert.match(forumView, /localSignedDateCst\s*===\s*getBeijingDateKey\(\)/);
});

test('后端签到列表缓存按北京时间自然日分键，且一键签到与强制刷新先失效缓存', () => {
  const gatewayReads = readRepo('crates/tieba/src/cache/gateway_reads.rs');
  const opsSign = readRepo('crates/server/src/routes/ops/sign.rs');
  const analysisRoute = readRepo('crates/server/src/routes/analysis.rs');

  assert.match(gatewayReads, /sign_forum_list:\{auth\}:\{cst_day\}/);
  assert.match(opsSign, /state\.read_cache\.invalidate_sign_list\(\);/);
  assert.match(analysisRoute, /if q\.refresh\.unwrap_or\(false\)\s*\{\s*state\.read_cache\.invalidate_sign_list\(\);/s);
});
