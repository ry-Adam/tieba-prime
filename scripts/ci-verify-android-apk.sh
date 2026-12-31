#!/usr/bin/env bash
set -euo pipefail

APK_PATH=""
EXPECTED_ABI=""
REQUIRE_RELEASE=0
MIN_BYTES=$((5 * 1024 * 1024))
MAX_BYTES=$((150 * 1024 * 1024))

usage() {
  cat <<'EOF'
Usage: bash scripts/ci-verify-android-apk.sh [options] [path/to/app.apk]

Options:
  --expected-abi <abi>  Require lib/<abi>/libtieba_prime_mobile_lib.so (e.g. arm64-v8a, armeabi-v7a, x86_64)
  --require-release     Fail if APK is debuggable (checked via aapt2 dump badging)
  --min-bytes <n>       Minimum APK size in bytes (default: 5 MiB)
  --max-bytes <n>       Maximum APK size in bytes (default: 150 MiB)
  -h, --help            Show help
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --expected-abi)
      EXPECTED_ABI="${2:-}"
      [[ -n "$EXPECTED_ABI" ]] || { echo "ERROR: --expected-abi requires a value" >&2; exit 1; }
      shift 2
      ;;
    --require-release)
      REQUIRE_RELEASE=1
      shift
      ;;
    --min-bytes)
      MIN_BYTES="${2:-}"
      shift 2
      ;;
    --max-bytes)
      MAX_BYTES="${2:-}"
      shift 2
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    -*)
      echo "ERROR: Unknown option: $1" >&2
      usage >&2
      exit 1
      ;;
    *)
      if [[ -n "$APK_PATH" ]]; then
        echo "ERROR: Multiple APK paths specified: '$APK_PATH' and '$1'" >&2
        exit 1
      fi
      APK_PATH="$1"
      shift
      ;;
  esac
done

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
APK_PATH="${APK_PATH:-$ROOT_DIR/apps/mobile/dist/TiebaPrime-arm64.apk}"

if [[ ! -f "$APK_PATH" ]]; then
  echo "ERROR: APK not found: $APK_PATH" >&2
  exit 1
fi

find_build_tool() {
  local tool="$1"
  if command -v "$tool" >/dev/null 2>&1; then
    command -v "$tool"
    return 0
  fi
  local sdk_root
  for sdk_root in "${ANDROID_HOME:-}" "${ANDROID_SDK_ROOT:-}" "$HOME/Android/Sdk" "/usr/local/lib/android/sdk"; do
    [[ -n "$sdk_root" && -d "$sdk_root/build-tools" ]] || continue
    local found
    found="$(find "$sdk_root/build-tools" -maxdepth 2 -type f -name "$tool" 2>/dev/null | sort -V | tail -n 1 || true)"
    if [[ -n "$found" && -x "$found" ]]; then
      printf '%s\n' "$found"
      return 0
    fi
  done
  return 1
}

APKSIGNER_BIN="$(find_build_tool apksigner || true)"
DEXDUMP_BIN="$(find_build_tool dexdump || true)"
AAPT2_BIN="$(find_build_tool aapt2 || true)"

if [[ -z "$APKSIGNER_BIN" ]]; then
  echo "ERROR: apksigner not found on PATH or in Android SDK build-tools" >&2
  exit 1
fi
if [[ -z "$DEXDUMP_BIN" ]]; then
  echo "ERROR: dexdump not found on PATH or in Android SDK build-tools" >&2
  exit 1
fi

echo "==> [verify-apk] Inspecting $APK_PATH"
TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/tp-verify-apk-XXXXXX")"
trap 'rm -rf "$TMP_DIR"' EXIT

# 1. File size bounds, ZIP integrity, required entries & ABI native lib checks
python3 - "$APK_PATH" "$EXPECTED_ABI" "$MIN_BYTES" "$MAX_BYTES" "$TMP_DIR" <<'PY'
import pathlib
import sys
import zipfile

apk_path = pathlib.Path(sys.argv[1])
expected_abi = sys.argv[2]
min_bytes = int(sys.argv[3])
max_bytes = int(sys.argv[4])
out_dir = pathlib.Path(sys.argv[5])

size = apk_path.stat().st_size
if size < min_bytes or size > max_bytes:
    print(
        f"ERROR: APK size {size} bytes out of expected range [{min_bytes}, {max_bytes}]",
        file=sys.stderr,
    )
    sys.exit(1)

with zipfile.ZipFile(apk_path, "r") as zf:
    bad_member = zf.testzip()
    if bad_member is not None:
        print(f"ERROR: Corrupted ZIP entry in APK: {bad_member}", file=sys.stderr)
        sys.exit(1)

    names = set(zf.namelist())
    if "AndroidManifest.xml" not in names:
        print("ERROR: APK missing AndroidManifest.xml", file=sys.stderr)
        sys.exit(1)

    dex_entries = sorted(n for n in names if n.startswith("classes") and n.endswith(".dex"))
    if not dex_entries:
        print("ERROR: APK missing classes*.dex", file=sys.stderr)
        sys.exit(1)

    so_entries = sorted(n for n in names if n.startswith("lib/") and n.endswith("/libtieba_prime_mobile_lib.so"))
    if not so_entries:
        print("ERROR: APK missing lib/*/libtieba_prime_mobile_lib.so", file=sys.stderr)
        sys.exit(1)

    if expected_abi:
        target_so = f"lib/{expected_abi}/libtieba_prime_mobile_lib.so"
        if target_so not in so_entries:
            print(f"ERROR: Expected native library {target_so} not found; got {so_entries}", file=sys.stderr)
            sys.exit(1)
        so_to_extract = [target_so]
    else:
        so_to_extract = so_entries

    for dex in dex_entries:
        zf.extract(dex, out_dir)
    for so in so_to_extract:
        info = zf.getinfo(so)
        if info.file_size < 1024 * 1024:
            print(f"ERROR: Native library {so} suspiciously small ({info.file_size} bytes)", file=sys.stderr)
            sys.exit(1)
        zf.extract(so, out_dir)

    print(
        f"  [OK] Size={size / (1024 * 1024):.2f} MiB, zip=ok, "
        f"dex={len(dex_entries)}, native_libs={[(s, zf.getinfo(s).file_size) for s in so_to_extract]}"
    )
PY

# 2. DEX class & JNI method declaration checks via dexdump (catches R8 over-stripping)
DEX_DUMP_TXT="$TMP_DIR/dexdump.txt"
: > "$DEX_DUMP_TXT"
for dex_file in "$TMP_DIR"/classes*.dex; do
  "$DEXDUMP_BIN" "$dex_file" >> "$DEX_DUMP_TXT"
done

python3 - "$DEX_DUMP_TXT" <<'PY'
import pathlib
import sys

dump = pathlib.Path(sys.argv[1]).read_text(encoding="utf-8", errors="replace")

required_classes = [
    "Lcom/tiebaprime/app/MainActivity;",
    "Lcom/tiebaprime/app/TauriActivity;",
    "Lcom/tiebaprime/app/TiebaPrimeBridgePlugin;",
    "Lcom/tiebaprime/app/TiebaLoginActivity;",
    "Lcom/tiebaprime/app/PatrolForegroundService;",
    "Lcom/tiebaprime/app/PatrolBootReceiver;",
    "Lcom/tiebaprime/app/PatrolReviveReceiver;",
    "Lcom/tiebaprime/app/PatrolTileService;",
    "Lcom/tiebaprime/app/PatrolWatchdogJobService;",
]
missing_classes = [cls for cls in required_classes if f"Class descriptor  : '{cls}'" not in dump]
if missing_classes:
    print("ERROR: Required class(es) missing from DEX (possible R8 stripping):", file=sys.stderr)
    for cls in missing_classes:
        print(f"  - {cls}", file=sys.stderr)
    sys.exit(1)

required_methods = [
    "nativeEnsureEmbeddedCore",
    "nativeGetStatusLine",
]
missing_methods = [m for m in required_methods if f"name          : '{m}'" not in dump]
if missing_methods:
    print("ERROR: Required JNI method declaration(s) missing from DEX:", file=sys.stderr)
    for m in missing_methods:
        print(f"  - {m}", file=sys.stderr)
    sys.exit(1)

print(
    f"  [OK] dexdump verified {len(required_classes)} required classes "
    f"and {len(required_methods)} JNI method declarations"
)
PY

# 3. Native .so dynamic JNI symbol export checks
READELF_BIN="$(command -v readelf || true)"
NM_BIN="$(command -v nm || true)"
if [[ -z "$READELF_BIN" && -z "$NM_BIN" ]]; then
  echo "ERROR: Neither readelf nor nm found to verify native .so JNI exports" >&2
  exit 1
fi

while IFS= read -r -d '' so_file; do
  if [[ -n "$READELF_BIN" ]]; then
    SYMS="$("$READELF_BIN" -Ws "$so_file")"
  else
    SYMS="$("$NM_BIN" -D "$so_file")"
  fi
  for sym in \
    Java_com_tiebaprime_app_PatrolForegroundService_nativeEnsureEmbeddedCore \
    Java_com_tiebaprime_app_PatrolForegroundService_nativeGetStatusLine \
    Java_com_tiebaprime_app_Rust_onCreate \
    Java_com_tiebaprime_app_Rust_ipc; do
    if ! printf '%s\n' "$SYMS" | grep -qF "$sym"; then
      echo "ERROR: Missing exported JNI symbol '$sym' in $so_file" >&2
      exit 1
    fi
  done
  echo "  [OK] Native JNI exports verified in ${so_file#"$TMP_DIR"/}"
done < <(find "$TMP_DIR/lib" -type f -name 'libtieba_prime_mobile_lib.so' -print0)

# 4. Release non-debuggable check
if [[ "$REQUIRE_RELEASE" -eq 1 ]]; then
  if [[ -z "$AAPT2_BIN" ]]; then
    echo "ERROR: aapt2 not found for --require-release check" >&2
    exit 1
  fi
  BADGING="$("$AAPT2_BIN" dump badging "$APK_PATH")"
  if printf '%s\n' "$BADGING" | grep -qF 'application-debuggable'; then
    echo "ERROR: APK is marked application-debuggable but --require-release was set" >&2
    exit 1
  fi
  echo "  [OK] APK is non-debuggable (release build)"
fi

# 5. Signature verification via apksigner
VERIFY_OUT="$("$APKSIGNER_BIN" verify --verbose "$APK_PATH" 2>&1)" || {
  echo "$VERIFY_OUT" >&2
  echo "ERROR: apksigner verify failed for $APK_PATH" >&2
  exit 1
}
if ! printf '%s\n' "$VERIFY_OUT" | grep -qE 'Verified using v[23] scheme .*: true'; then
  echo "$VERIFY_OUT" >&2
  echo "ERROR: APK is not signed with v2 or v3 signature scheme" >&2
  exit 1
fi
echo "  [OK] apksigner verify passed (v2/v3 signature valid)"
echo "✅ Android APK verification passed: $APK_PATH"
