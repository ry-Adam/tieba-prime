#!/usr/bin/env bash
set -euo pipefail

# Black-box smoke test for the built Tieba Prime Lite single binary (`embed-web`).
# Usage: bash scripts/ci-smoke-lite.sh [--expected-version <semver>] <path-to-tieba-prime-binary>

EXPECTED_VERSION=""
BIN_PATH=""
while [ $# -gt 0 ]; do
  case "$1" in
    --expected-version)
      EXPECTED_VERSION="${2:-}"
      EXPECTED_VERSION="${EXPECTED_VERSION#v}"
      shift 2
      ;;
    -h|--help)
      echo "Usage: bash scripts/ci-smoke-lite.sh [--expected-version <semver>] <executable-tieba-prime-binary>"
      exit 0
      ;;
    *)
      if [ -z "$BIN_PATH" ]; then
        BIN_PATH="$1"
      else
        echo "ERROR: Unexpected argument: $1" >&2
        exit 1
      fi
      shift
      ;;
  esac
done

if [ -z "$BIN_PATH" ] || [ ! -x "$BIN_PATH" ]; then
  echo "ERROR: Usage: bash scripts/ci-smoke-lite.sh [--expected-version <semver>] <executable-tieba-prime-binary>" >&2
  exit 1
fi

TMP_DIR="$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/tp-lite-smoke-XXXXXX")"
DATA_DIR="$TMP_DIR/data"
mkdir -p "$DATA_DIR"
SERVER_PID=""
SERVER_LOG="$TMP_DIR/server.log"

stop_server() {
  if [ -n "$SERVER_PID" ] && kill -0 "$SERVER_PID" 2>/dev/null; then
    kill "$SERVER_PID" 2>/dev/null || true
    for _ in $(seq 1 30); do
      if ! kill -0 "$SERVER_PID" 2>/dev/null; then
        break
      fi
      sleep 0.1
    done
    if kill -0 "$SERVER_PID" 2>/dev/null; then
      kill -9 "$SERVER_PID" 2>/dev/null || true
    fi
    wait "$SERVER_PID" 2>/dev/null || true
  fi
  SERVER_PID=""
}

cleanup() {
  stop_server
  rm -rf "$TMP_DIR"
}
trap cleanup EXIT

pick_free_port() {
  python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1]); s.close()'
}

wait_for_health() {
  local port="$1"
  local body=""
  for _ in $(seq 1 60); do
    if body="$(curl -fsS "http://127.0.0.1:${port}/api/health" 2>/dev/null)"; then
      python3 - "$body" "$EXPECTED_VERSION" <<'PY'
import json, sys
payload = json.loads(sys.argv[1])
expected_ver = sys.argv[2]
if payload.get("ok") is not True:
    raise SystemExit(f"ERROR: Unexpected /api/health payload: {payload}")
if expected_ver:
    data = payload.get("data") if isinstance(payload.get("data"), dict) else payload
    reported = str(data.get("version", "")).lstrip("v")
    if reported != expected_ver:
        raise SystemExit(f"ERROR: /api/health version mismatch: expected '{expected_ver}', got '{reported}'")
PY
      return 0
    fi
    if [ -n "$SERVER_PID" ] && ! kill -0 "$SERVER_PID" 2>/dev/null; then
      echo "ERROR: Lite binary exited prematurely" >&2
      cat "$SERVER_LOG" >&2 || true
      exit 1
    fi
    sleep 0.5
  done
  echo "ERROR: Lite binary /api/health timed out on port ${port}" >&2
  cat "$SERVER_LOG" >&2 || true
  exit 1
}

echo "==> [smoke-lite] Binary: $BIN_PATH"

# Pass 1: Fresh loopback Lite boot (no master key, no auth token)
# Verifies auto master.key (0600), /api/health ok=true, / serves HTML, and spoofed Host rejection.
PORT1="$(pick_free_port)"
echo "==> [smoke-lite] 1/2 Fresh loopback boot on 127.0.0.1:${PORT1} (data_dir=$DATA_DIR)"
env -u TIEBA_PRIME_MASTER_KEY -u TIEBA_PRIME_LOCAL_TOKEN -u TIEBA_PRIME_API_TOKEN -u TIEBA_PRIME_ADMIN_PASSWORD \
  "$BIN_PATH" --host 127.0.0.1 --port "$PORT1" --data-dir "$DATA_DIR" --no-open >"$SERVER_LOG" 2>&1 &
SERVER_PID=$!

wait_for_health "$PORT1"
echo "  [OK] GET /api/health -> ok: true"

KEY_FILE="$DATA_DIR/master.key"
if [ ! -f "$KEY_FILE" ]; then
  echo "ERROR: Expected auto-generated master.key at $KEY_FILE" >&2
  cat "$SERVER_LOG" >&2 || true
  exit 1
fi
python3 - "$KEY_FILE" <<'PY'
import os, pathlib, stat, sys
p = pathlib.Path(sys.argv[1])
content = p.read_text(encoding="utf-8").strip()
if len(content) < 32:
    raise SystemExit(f"ERROR: master.key too short ({len(content)} chars)")
mode = stat.S_IMODE(os.stat(p).st_mode)
if mode != 0o600:
    raise SystemExit(f"ERROR: master.key mode is {oct(mode)}, expected 0o600")
print(f"  [OK] master.key auto-generated ({len(content)} chars, mode 0600)")
PY

INDEX_HTML="$(curl -fsS "http://127.0.0.1:${PORT1}/")"
if ! grep -qiE '<!doctype html|<html' <<< "$INDEX_HTML"; then
  echo "ERROR: GET / did not return HTML" >&2
  exit 1
fi
if ! grep -qiE 'tieba|<div id="app"' <<< "$INDEX_HTML"; then
  echo "ERROR: GET / HTML does not contain expected app markup (Tieba or <div id=\"app\")" >&2
  exit 1
fi
echo "  [OK] GET / -> HTML with Tieba app markup"

READ_STATUS="$(curl -sS -o "$TMP_DIR/accounts.json" -w '%{http_code}' "http://127.0.0.1:${PORT1}/api/accounts")"
if [ "$READ_STATUS" != "200" ]; then
  echo "ERROR: Expected SQLite-backed GET /api/accounts -> 200 on fresh loopback boot, got HTTP ${READ_STATUS}" >&2
  cat "$TMP_DIR/accounts.json" >&2 || true
  exit 1
fi
echo "  [OK] GET /api/accounts -> 200 (SQLite read path healthy)"

SPOOF_STATUS="$(curl -sS -o "$TMP_DIR/spoof.json" -w '%{http_code}' -H 'Host: evil.example' "http://127.0.0.1:${PORT1}/api/accounts")"
if [ "$SPOOF_STATUS" -lt 400 ] || [ "$SPOOF_STATUS" -ge 500 ]; then
  echo "ERROR: Expected spoofed Host: evil.example to be rejected with 4xx, got HTTP ${SPOOF_STATUS}" >&2
  cat "$TMP_DIR/spoof.json" >&2 || true
  exit 1
fi
echo "  [OK] Spoofed Host: evil.example rejected (HTTP ${SPOOF_STATUS})"

stop_server

# Pass 2: Authenticated boot reusing generated master.key
# Verifies unauthenticated /api/accounts -> 401 and Bearer auth -> 200.
PORT2="$(pick_free_port)"
SMOKE_TOKEN="ci-smoke-token-$(python3 -c 'import secrets; print(secrets.token_hex(16))')"
echo "==> [smoke-lite] 2/2 Authenticated restart on 127.0.0.1:${PORT2} (reusing master.key)"
env -u TIEBA_PRIME_MASTER_KEY -u TIEBA_PRIME_API_TOKEN -u TIEBA_PRIME_ADMIN_PASSWORD \
  TIEBA_PRIME_LOCAL_TOKEN="$SMOKE_TOKEN" \
  "$BIN_PATH" --host 127.0.0.1 --port "$PORT2" --data-dir "$DATA_DIR" --no-open >"$SERVER_LOG" 2>&1 &
SERVER_PID=$!

wait_for_health "$PORT2"

UNAUTH_STATUS="$(curl -sS -o /dev/null -w '%{http_code}' "http://127.0.0.1:${PORT2}/api/accounts")"
if [ "$UNAUTH_STATUS" != "401" ]; then
  echo "ERROR: Expected unauthenticated GET /api/accounts -> 401, got HTTP ${UNAUTH_STATUS}" >&2
  exit 1
fi
echo "  [OK] Unauthenticated GET /api/accounts -> 401"

AUTH_STATUS="$(curl -sS -o /dev/null -w '%{http_code}' -H "Authorization: Bearer ${SMOKE_TOKEN}" "http://127.0.0.1:${PORT2}/api/accounts")"
if [ "$AUTH_STATUS" != "200" ]; then
  echo "ERROR: Expected authenticated GET /api/accounts -> 200, got HTTP ${AUTH_STATUS}" >&2
  exit 1
fi
echo "  [OK] Authenticated GET /api/accounts -> 200"

stop_server
echo "✅ Lite binary black-box smoke passed!"
