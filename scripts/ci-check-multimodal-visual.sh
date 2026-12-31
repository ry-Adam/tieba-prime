#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export PATH="$HOME/.cargo/bin:$PATH"

# Allow CI or callers to override target directory and prebuilt server binary.
CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT_DIR/target}"
export CARGO_TARGET_DIR

echo "=== [1/2] Rust Multimodal / Vision Integration Tests ==="
cargo test -p tieba-prime --test multimodal_vision_e2e -- --nocapture

echo "=== [2/2] Playwright Automated Visual & Multimodal Rendering Gate ==="
if [[ -z "${TIEBA_PRIME_SERVER_BIN:-}" ]]; then
  DEFAULT_BIN="$CARGO_TARGET_DIR/debug/tieba-prime"
  if [[ ! -x "$DEFAULT_BIN" ]]; then
    echo "Building tieba-prime server binary into $DEFAULT_BIN ..."
    cargo build -p tieba-prime --bin tieba-prime
  fi
  export TIEBA_PRIME_SERVER_BIN="$DEFAULT_BIN"
fi

if [[ ! -x "$TIEBA_PRIME_SERVER_BIN" ]]; then
  echo "ERROR: TIEBA_PRIME_SERVER_BIN is not executable: $TIEBA_PRIME_SERVER_BIN" >&2
  exit 1
fi

echo "Using TIEBA_PRIME_SERVER_BIN=$TIEBA_PRIME_SERVER_BIN"
(
  cd "$ROOT_DIR/tests/e2e"
  npx playwright test visual-gate.spec.ts --project=desktop-light --workers=1 --reporter=list
)

echo "=== Multimodal & Visual Gate PASSED ==="
echo "Artifacts written to: $ROOT_DIR/tests/e2e/test-results/visual-gate/"
