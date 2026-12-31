#!/usr/bin/env bash
set -euo pipefail

# Upgrade smoke test: boots a previous release binary against a fresh SQLite DB,
# writes a real record via the public local API, stops cleanly, then boots the
# candidate binary against the exact same DB and verifies migrations + data intact.

CANDIDATE=""
PREV_BIN=""
REPO="ry-Adam/tieba-prime"
ALLOW_NO_PREVIOUS=0

usage() {
  cat <<'EOF'
Usage: bash scripts/ci-upgrade-smoke.sh --candidate <path> [options]

Options:
  --candidate <path>     Path to candidate tieba-prime executable (required)
  --prev-bin <path>      Path to previous release tieba-prime executable
  --repo <owner/name>    GitHub repository for fetching latest release (default: ry-Adam/tieba-prime)
  --allow-no-previous    Exit 0 if no compatible previous GitHub release asset is found
  -h, --help             Show this help message
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --candidate)
      CANDIDATE="${2:-}"
      shift 2
      ;;
    --prev-bin)
      PREV_BIN="${2:-}"
      shift 2
      ;;
    --repo)
      REPO="${2:-}"
      shift 2
      ;;
    --allow-no-previous)
      ALLOW_NO_PREVIOUS=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "ERROR: Unknown argument: $1" >&2
      usage
      exit 1
      ;;
  esac
done

if [[ -z "$CANDIDATE" || ! -x "$CANDIDATE" ]]; then
  echo "ERROR: --candidate must point to an executable tieba-prime binary" >&2
  exit 1
fi

TMP_DIR="$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/tp-upgrade-smoke-XXXXXX")"
DATA_DIR="$TMP_DIR/data"
DB_PATH="$TMP_DIR/upgrade.db"
mkdir -p "$DATA_DIR"
SERVER_PID=""
SERVER_LOG="$TMP_DIR/server.log"

stop_server() {
  if [[ -n "$SERVER_PID" ]] && kill -0 "$SERVER_PID" 2>/dev/null; then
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
  local label="$2"
  for _ in $(seq 1 60); do
    if curl -fsS "http://127.0.0.1:${port}/api/health" >/dev/null 2>&1; then
      return 0
    fi
    if [[ -n "$SERVER_PID" ]] && ! kill -0 "$SERVER_PID" 2>/dev/null; then
      echo "ERROR: ${label} exited prematurely" >&2
      cat "$SERVER_LOG" >&2 || true
      exit 1
    fi
    sleep 0.5
  done
  echo "ERROR: ${label} /api/health timed out on port ${port}" >&2
  cat "$SERVER_LOG" >&2 || true
  exit 1
}

download_previous_release() {
  local api_url="https://api.github.com/repos/${REPO}/releases/latest"
  local auth_args=()
  if [[ -n "${GH_TOKEN:-}" ]]; then
    auth_args=(-H "Authorization: Bearer ${GH_TOKEN}")
  elif [[ -n "${GITHUB_TOKEN:-}" ]]; then
    auth_args=(-H "Authorization: Bearer ${GITHUB_TOKEN}")
  fi

  local meta_json="$TMP_DIR/latest-release.json"
  if ! curl -fsSL "${auth_args[@]}" -H "Accept: application/vnd.github+json" "$api_url" -o "$meta_json"; then
    if [[ "$ALLOW_NO_PREVIOUS" -eq 1 ]]; then
      echo "[upgrade-smoke] No published latest release available for ${REPO}; skipping (--allow-no-previous)."
      exit 0
    fi
    echo "ERROR: Failed to fetch latest release metadata from ${api_url}" >&2
    exit 1
  fi

  local asset_url
  asset_url="$(python3 - "$meta_json" <<'PY'
import json, re, sys
data = json.loads(open(sys.argv[1], encoding="utf-8").read())
pat = re.compile(r"tieba.?prime.*linux.*x64.*lite.*\.tar\.gz$", re.I)
for asset in data.get("assets", []):
    name = asset.get("name", "")
    if pat.search(name):
        print(asset.get("browser_download_url", ""))
        break
PY
)"
  if [[ -z "$asset_url" ]]; then
    if [[ "$ALLOW_NO_PREVIOUS" -eq 1 ]]; then
      echo "[upgrade-smoke] Latest release has no matching Linux x64 Lite tarball; skipping (--allow-no-previous)."
      exit 0
    fi
    echo "ERROR: Latest release has no matching Linux x64 Lite tarball" >&2
    exit 1
  fi

  echo "==> [upgrade-smoke] Downloading previous release: $asset_url"
  local tarball="$TMP_DIR/prev-lite.tar.gz"
  curl -fsSL "${auth_args[@]}" "$asset_url" -o "$tarball"
  mkdir -p "$TMP_DIR/prev-extract"
  tar -xzf "$tarball" -C "$TMP_DIR/prev-extract"
  PREV_BIN="$(find "$TMP_DIR/prev-extract" -type f -name 'tieba-prime' | head -n 1)"
  if [[ -z "$PREV_BIN" || ! -f "$PREV_BIN" ]]; then
    echo "ERROR: Extracted archive does not contain tieba-prime binary" >&2
    exit 1
  fi
  chmod +x "$PREV_BIN"
}

if [[ -z "$PREV_BIN" ]]; then
  download_previous_release
elif [[ ! -x "$PREV_BIN" ]]; then
  echo "ERROR: --prev-bin is not executable: $PREV_BIN" >&2
  exit 1
fi

SEED_ID="upgrade-smoke-lore-001"
SEED_TITLE="Upgrade Smoke Sentinel"
SEED_CONTENT="persisted-across-upgrade-$(date +%s)"

PORT1="$(pick_free_port)"
echo "==> [upgrade-smoke] 1/2 Booting previous binary on 127.0.0.1:${PORT1}"
env -u TIEBA_PRIME_MASTER_KEY -u TIEBA_PRIME_LOCAL_TOKEN -u TIEBA_PRIME_API_TOKEN -u TIEBA_PRIME_ADMIN_PASSWORD \
  "$PREV_BIN" --host 127.0.0.1 --port "$PORT1" --data-dir "$DATA_DIR" \
  --database-url "sqlite://${DB_PATH}?mode=rwc" --no-open >"$SERVER_LOG" 2>&1 &
SERVER_PID=$!

wait_for_health "$PORT1" "previous binary"

curl -fsS -X POST "http://127.0.0.1:${PORT1}/api/rules/lore" \
  -H "Content-Type: application/json" \
  -d "{
    \"id\": \"${SEED_ID}\",
    \"title\": \"${SEED_TITLE}\",
    \"category\": \"smoke\",
    \"enabled\": true,
    \"always_active\": false,
    \"primary_keywords\": [\"upgrade-smoke\"],
    \"secondary_keywords\": [],
    \"secondary_logic\": \"and_any\",
    \"is_regex\": false,
    \"priority\": 1,
    \"content\": \"${SEED_CONTENT}\",
    \"shared_with_assistant\": false,
    \"updated_at\": \"2026-01-01T00:00:00Z\"
  }" >/dev/null
echo "  [OK] Seeded lore entry '${SEED_ID}' on previous binary"

stop_server

PORT2="$(pick_free_port)"
echo "==> [upgrade-smoke] 2/2 Booting candidate binary against existing DB on 127.0.0.1:${PORT2}"
env -u TIEBA_PRIME_MASTER_KEY -u TIEBA_PRIME_LOCAL_TOKEN -u TIEBA_PRIME_API_TOKEN -u TIEBA_PRIME_ADMIN_PASSWORD \
  "$CANDIDATE" --host 127.0.0.1 --port "$PORT2" --data-dir "$DATA_DIR" \
  --database-url "sqlite://${DB_PATH}?mode=rwc" --no-open >"$SERVER_LOG" 2>&1 &
SERVER_PID=$!

wait_for_health "$PORT2" "candidate binary"

LORE_JSON="$(curl -fsS "http://127.0.0.1:${PORT2}/api/rules/lore")"
python3 - "$LORE_JSON" "$SEED_ID" "$SEED_CONTENT" <<'PY'
import json, sys
payload = json.loads(sys.argv[1])
seed_id, seed_content = sys.argv[2], sys.argv[3]
items = payload.get("data", payload) if isinstance(payload, dict) else payload
for item in items:
    if item.get("id") == seed_id and item.get("content") == seed_content:
        print(f"  [OK] Verified '{seed_id}' survived upgrade with identical content")
        sys.exit(0)
raise SystemExit(f"ERROR: Seeded record '{seed_id}' missing or corrupted after upgrade")
PY

stop_server
echo "✅ Upgrade smoke test passed!"
