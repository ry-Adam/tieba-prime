#!/usr/bin/env bash
set -euo pipefail

export PATH="$HOME/.cargo/bin:$HOME/.local/bin:$PATH"
ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT_DIR"

TIER="${1:-all}"
PNPM_CMD="pnpm"
if ! command -v pnpm >/dev/null 2>&1; then
  PNPM_CMD="npx --yes pnpm@12.14.0"
fi

ts_now() { date +%s; }

run_t0() {
  local s=$(ts_now)
  echo ">>> [T0] 静态门禁 + Rust 核心单测 + 前端/桌面类型检查"
  bash scripts/quality-gate.sh
  if [ -d "apps/desktop/node_modules" ]; then
    npm --prefix apps/desktop run typecheck
    npm --prefix apps/desktop run test
  fi
  echo ">>> [T0] 完成 ($(($(ts_now) - s))s)"
}

run_t1() {
  local s=$(ts_now)
  echo ">>> [T1] 服务端集成测试 + 50 条离线黄金规则评测"
  cargo test -p tieba-prime-engine --test eval_golden -- --nocapture
  cargo test -p tieba-prime --test api_integration -- --nocapture
  echo ">>> [T1] 完成 ($(($(ts_now) - s))s)"
}

run_t2() {
  local s=$(ts_now)
  echo ">>> [T2] 极速全端 E2E（tmpfs SQLite + 4 路并发 + 全页面 DOM 体检 + 截图矩阵）"
  if [ ! -d "apps/web/dist" ]; then
    $PNPM_CMD --filter @tieba-prime/web build
  fi
  cargo build -p tieba-prime --bin tieba-prime

  local port="${TIEBA_PRIME_E2E_PORT:-18799}"
  local db_dir="/dev/shm/tieba-prime-e2e-$$"
  mkdir -p "$db_dir"
  local db_url="sqlite://${db_dir}/e2e.db?mode=rwc"
  local server_log="${db_dir}/server.log"

  "$ROOT_DIR/target/debug/tieba-prime" \
    --host 127.0.0.1 \
    --port "$port" \
    --database-url "$db_url" \
    --mode desktop_local \
    --fixture-mode >"$server_log" 2>&1 &
  local server_pid=$!

  cleanup_t2() {
    kill "$server_pid" 2>/dev/null || true
    wait "$server_pid" 2>/dev/null || true
    rm -rf "$db_dir"
  }
  trap cleanup_t2 RETURN

  local ready=0
  for _ in $(seq 1 60); do
    if curl -fsS "http://127.0.0.1:${port}/api/health" >/dev/null 2>&1; then
      ready=1
      break
    fi
    sleep 0.1
  done
  if [ "$ready" -ne 1 ]; then
    echo "ERROR: tieba-prime failed to start in fixture mode" >&2
    cat "$server_log" >&2 || true
    return 1
  fi

  if [ ! -d "tests/e2e/node_modules" ]; then
    (cd tests/e2e && $PNPM_CMD install --no-frozen-lockfile)
  fi

  (cd tests/e2e && TIEBA_PRIME_E2E_URL="http://127.0.0.1:${port}" npx playwright test --project=desktop-light --project=mobile-light)
  (cd tests/e2e && node helpers/contact-sheet.mjs)
  echo ">>> [T2] 完成 ($(($(ts_now) - s))s)"
}

run_t3() {
  local s=$(ts_now)
  echo ">>> [T3] 真 Electron 窗口实测 (xvfb-run + playwright._electron)"
  if [ ! -d "apps/desktop/dist" ]; then
    $PNPM_CMD --filter @tieba-prime/desktop build
  fi
  if [ ! -d "tests/e2e/node_modules" ]; then
    (cd tests/e2e && $PNPM_CMD install --no-frozen-lockfile)
  fi
  xvfb-run --auto-servernum --server-args="-screen 0 1440x900x24" \
    bash -lc "cd '$ROOT_DIR/tests/e2e' && npx playwright test --project=electron"
  echo ">>> [T3] 完成 ($(($(ts_now) - s))s)"
}

run_t4() {
  local s=$(ts_now)
  echo ">>> [T4] 真号双白名单安全沙盒冒烟"
  if [ -z "${TIEBA_PRIME_TEST_BDUSS:-}" ] || [ -z "${TIEBA_PRIME_TEST_ALLOWED_FIDS:-}" ]; then
    echo "ERROR: 请先设置 TIEBA_PRIME_TEST_BDUSS 与 TIEBA_PRIME_TEST_ALLOWED_FIDS（可选 TIEBA_PRIME_TEST_ALLOWED_TARGETS）" >&2
    return 1
  fi
  cargo test -p tieba-prime-tieba --test smoke_real_tieba -- --ignored --nocapture
  echo ">>> [T4] 完成 ($(($(ts_now) - s))s)"
}

case "$TIER" in
  t0) run_t0 ;;
  t1) run_t1 ;;
  t2) run_t2 ;;
  t3) run_t3 ;;
  t4) run_t4 ;;
  all)
    run_t0
    run_t1
    run_t2
    run_t3
    ;;
  *)
    echo "Usage: bash scripts/fast-verify.sh [t0|t1|t2|t3|t4|all]" >&2
    exit 1
    ;;
esac
