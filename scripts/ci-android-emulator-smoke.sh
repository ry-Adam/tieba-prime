#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ANDROID_DIR="$ROOT_DIR/apps/mobile/src-tauri/gen/android"

PACKAGE="com.tiebaprime.app"
ACTIVITY=".MainActivity"
APK_PATH=""
TEST_APK_PATH=""
RUN_CONNECTED_TESTS=0
GRADLE_VARIANT=""
SKIP_RUST_BUILD=0
UNINSTALL_FIRST=0
EXPECTED_ABI=""
ARTIFACT_DIR="$ROOT_DIR/artifacts/android-emulator-smoke"
BOOT_TIMEOUT=180
SETTLE_SECONDS=8
SPLASH_TIMEOUT=20
SKIP_SPLASH_CHECK=0
ORIG_ACCEL_ROT=""
ORIG_USER_ROT=""
ROTATION_CHANGED=0

usage() {
  cat <<'EOF'
Usage: bash scripts/ci-android-emulator-smoke.sh [options]

Runs real Android Emulator / Device smoke & crash checks against a booted adb target.

Options:
  --apk <path>                 Install this target APK before launching MainActivity
  --test-apk <path>            Install this androidTest APK and run am instrument
  --run-connected-tests        Run Gradle ./gradlew :app:connected<Variant>AndroidTest
  --gradle-variant <variant>   Explicit Gradle variant (e.g. X86_64Debug, Arm64Debug, UniversalDebug)
  --skip-rust-build            Pass -x rustBuild<Arch>Debug when running Gradle connected tests
  --uninstall-first            Uninstall existing package before installing --apk (e.g. debug -> release)
  --expected-abi <abi>         Verify device ABI list supports this ABI (e.g. x86_64, arm64-v8a)
  --package <pkg>              Application ID (default: com.tiebaprime.app)
  --activity <component>       Launch activity (default: .MainActivity)
  --artifact-dir <dir>         Directory for screenshots, UI dumps, and logcat evidence
  --boot-timeout <sec>         Seconds to wait for sys.boot_completed=1 (default: 180)
  --settle-seconds <sec>       Seconds to let MainActivity + Rust core settle (default: 8)
  --splash-timeout <sec>       Seconds to wait for splash screen to exit (default: 20)
  --skip-splash-check          Skip enforcing that splash screen exits (disabled by default)
  -h, --help                   Show help
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --apk)
      APK_PATH="${2:-}"
      [[ -n "$APK_PATH" ]] || { echo "ERROR: --apk requires a path" >&2; exit 1; }
      shift 2
      ;;
    --test-apk)
      TEST_APK_PATH="${2:-}"
      [[ -n "$TEST_APK_PATH" ]] || { echo "ERROR: --test-apk requires a path" >&2; exit 1; }
      shift 2
      ;;
    --run-connected-tests)
      RUN_CONNECTED_TESTS=1
      shift
      ;;
    --gradle-variant)
      GRADLE_VARIANT="${2:-}"
      [[ -n "$GRADLE_VARIANT" ]] || { echo "ERROR: --gradle-variant requires a value" >&2; exit 1; }
      shift 2
      ;;
    --skip-rust-build)
      SKIP_RUST_BUILD=1
      shift
      ;;
    --uninstall-first)
      UNINSTALL_FIRST=1
      shift
      ;;
    --expected-abi)
      EXPECTED_ABI="${2:-}"
      [[ -n "$EXPECTED_ABI" ]] || { echo "ERROR: --expected-abi requires a value" >&2; exit 1; }
      shift 2
      ;;
    --package)
      PACKAGE="${2:-}"
      [[ -n "$PACKAGE" ]] || { echo "ERROR: --package requires a value" >&2; exit 1; }
      shift 2
      ;;
    --activity)
      ACTIVITY="${2:-}"
      [[ -n "$ACTIVITY" ]] || { echo "ERROR: --activity requires a value" >&2; exit 1; }
      shift 2
      ;;
    --artifact-dir)
      ARTIFACT_DIR="${2:-}"
      [[ -n "$ARTIFACT_DIR" ]] || { echo "ERROR: --artifact-dir requires a value" >&2; exit 1; }
      shift 2
      ;;
    --boot-timeout)
      BOOT_TIMEOUT="${2:-}"
      shift 2
      ;;
    --settle-seconds)
      SETTLE_SECONDS="${2:-}"
      shift 2
      ;;
    --splash-timeout)
      SPLASH_TIMEOUT="${2:-}"
      shift 2
      ;;
    --skip-splash-check)
      SKIP_SPLASH_CHECK=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "ERROR: Unknown option: $1" >&2
      usage >&2
      exit 1
      ;;
  esac
done

export PATH="$HOME/.local/bin:${ANDROID_HOME:-$HOME/Android/Sdk}/platform-tools:$PATH"
if ! command -v adb >/dev/null 2>&1; then
  echo "ERROR: adb not found on PATH" >&2
  exit 1
fi

if [[ -n "$APK_PATH" && ! -f "$APK_PATH" ]]; then
  echo "ERROR: APK not found: $APK_PATH" >&2
  exit 1
fi
if [[ -n "$TEST_APK_PATH" && ! -f "$TEST_APK_PATH" ]]; then
  echo "ERROR: androidTest APK not found: $TEST_APK_PATH" >&2
  exit 1
fi

mkdir -p "$ARTIFACT_DIR"
OBSERVED_PIDS_FILE="$ARTIFACT_DIR/.observed-pids.txt"
: > "$OBSERVED_PIDS_FILE"

record_pid() {
  local pid="$1"
  [[ -n "$pid" ]] || return 0
  printf '%s\n' "$pid" >> "$OBSERVED_PIDS_FILE"
}

capture_screenshot() {
  local name="$1"
  local out="$ARTIFACT_DIR/$name"
  if adb exec-out screencap -p > "$out" 2>/dev/null; then
    local size
    size="$(wc -c < "$out" | tr -d ' ')"
    if [[ "$size" -gt 1024 ]] && python3 - "$out" <<'PY'
import pathlib, sys
data = pathlib.Path(sys.argv[1]).read_bytes()[:8]
sys.exit(0 if data == b"\x89PNG\r\n\x1a\n" else 1)
PY
    then
      echo "  [ARTIFACT] Screenshot saved: $out (${size} bytes)"
      return 0
    fi
  fi
  echo "  [WARN] Failed to capture valid PNG screenshot: $out" >&2
  return 0
}

capture_ui_dump() {
  local name="$1"
  local remote="/sdcard/tp_smoke_window_dump.xml"
  local out="$ARTIFACT_DIR/$name"
  adb shell rm -f "$remote" >/dev/null 2>&1 || true
  if adb shell uiautomator dump "$remote" >/dev/null 2>&1 && adb pull "$remote" "$out" >/dev/null 2>&1; then
    echo "  [ARTIFACT] UI hierarchy saved: $out"
  else
    echo "  [WARN] uiautomator dump failed for $name" >&2
  fi
  adb shell rm -f "$remote" >/dev/null 2>&1 || true
}

cleanup() {
  local rc=$?
  if [[ "$ROTATION_CHANGED" -eq 1 ]]; then
    if [[ -n "$ORIG_USER_ROT" ]]; then
      adb shell settings put system user_rotation "$ORIG_USER_ROT" >/dev/null 2>&1 || true
    fi
    if [[ -n "$ORIG_ACCEL_ROT" ]]; then
      adb shell settings put system accelerometer_rotation "$ORIG_ACCEL_ROT" >/dev/null 2>&1 || true
    fi
  fi
  if [[ "$rc" -ne 0 ]]; then
    capture_screenshot "99-failure.png" || true
  fi
  adb logcat -d -v threadtime > "$ARTIFACT_DIR/logcat-full.txt" 2>/dev/null || true
  rm -f "$OBSERVED_PIDS_FILE" || true
  exit "$rc"
}
trap cleanup EXIT

echo "==> [emulator-smoke] Waiting for Android device/emulator..."
adb wait-for-device

BOOT_DEADLINE=$((SECONDS + BOOT_TIMEOUT))
while true; do
  BOOT_COMPLETED="$(adb shell getprop sys.boot_completed 2>/dev/null | tr -d '\r\n' || true)"
  PM_READY="$(adb shell pm path android 2>/dev/null | tr -d '\r\n' || true)"
  if [[ "$BOOT_COMPLETED" == "1" && -n "$PM_READY" ]]; then
    break
  fi
  if [[ "$SECONDS" -ge "$BOOT_DEADLINE" ]]; then
    echo "ERROR: Timed out after ${BOOT_TIMEOUT}s waiting for Android boot completion" >&2
    exit 1
  fi
  sleep 2
done

DEVICE_ABI="$(adb shell getprop ro.product.cpu.abi | tr -d '\r\n')"
DEVICE_ABILIST="$(adb shell getprop ro.product.cpu.abilist | tr -d '\r\n')"
API_LEVEL="$(adb shell getprop ro.build.version.sdk | tr -d '\r\n')"
echo "  [DEVICE] API=${API_LEVEL} ABI=${DEVICE_ABI} ABILIST=${DEVICE_ABILIST}"

if [[ -n "$EXPECTED_ABI" ]]; then
  if [[ ",${DEVICE_ABILIST}," != *",${EXPECTED_ABI},"* && "$DEVICE_ABI" != "$EXPECTED_ABI" ]]; then
    echo "ERROR: Connected device ABI list ($DEVICE_ABILIST) does not support expected ABI '$EXPECTED_ABI'" >&2
    exit 1
  fi
  echo "  [OK] Device supports expected ABI: $EXPECTED_ABI"
fi

# Wake screen & dismiss keyguard cleanly
adb shell input keyevent KEYCODE_WAKEUP >/dev/null 2>&1 || true
adb shell wm dismiss-keyguard >/dev/null 2>&1 || true

# Clear logcat so crash/JNI/ANR checks reflect strictly this test run
adb logcat -c >/dev/null 2>&1 || true

if [[ "$UNINSTALL_FIRST" -eq 1 ]]; then
  echo "==> [emulator-smoke] Uninstalling previous $PACKAGE (if installed)..."
  adb uninstall "$PACKAGE" >/dev/null 2>&1 || true
fi

if [[ -n "$APK_PATH" ]]; then
  echo "==> [emulator-smoke] Installing APK: $APK_PATH"
  if ! adb install -r -t -g "$APK_PATH" >/dev/null 2>&1; then
    echo "  [INFO] Retrying install without -g..."
    adb install -r -t "$APK_PATH"
  fi
  INSTALLED_PATH="$(adb shell pm path "$PACKAGE" | tr -d '\r\n')"
  if [[ -z "$INSTALLED_PATH" ]]; then
    echo "ERROR: Package $PACKAGE not present after install" >&2
    exit 1
  fi
  echo "  [OK] Installed $PACKAGE ($INSTALLED_PATH)"
  if [[ "${API_LEVEL:-0}" -ge 33 ]]; then
    adb shell pm grant "$PACKAGE" android.permission.POST_NOTIFICATIONS >/dev/null 2>&1 || true
  fi
fi

if [[ -n "$TEST_APK_PATH" ]]; then
  echo "==> [emulator-smoke] Installing androidTest APK: $TEST_APK_PATH"
  adb install -r -t "$TEST_APK_PATH"
  echo "==> [emulator-smoke] Running instrumentation tests via am instrument..."
  INSTR_OUT="$ARTIFACT_DIR/instrumentation.txt"
  set +e
  adb shell am instrument -w -r "${PACKAGE}.test/androidx.test.runner.AndroidJUnitRunner" > "$INSTR_OUT" 2>&1
  INSTR_RC=$?
  set -e
  cat "$INSTR_OUT"
  if [[ "$INSTR_RC" -ne 0 ]]; then
    echo "ERROR: am instrument exited with code $INSTR_RC" >&2
    exit 1
  fi
  python3 - "$INSTR_OUT" <<'PY'
import pathlib, re, sys
text = pathlib.Path(sys.argv[1]).read_text(encoding="utf-8", errors="replace")
bad_patterns = (
    r"FAILURES!!!",
    r"INSTRUMENTATION_FAILED",
    r"Process crashed",
    r"INSTRUMENTATION_STATUS_CODE:\s*-[1-9]\d*",
)
for pat in bad_patterns:
    if re.search(pat, text):
        print(f"ERROR: Instrumentation output matched failure pattern: {pat}", file=sys.stderr)
        sys.exit(1)
ok_summary = bool(re.search(r"^OK \([1-9]\d* tests?\)", text, re.MULTILINE))
passed_status = len(re.findall(r"^INSTRUMENTATION_STATUS_CODE:\s*0\s*$", text, re.MULTILINE))
instr_code_ok = bool(re.search(r"^INSTRUMENTATION_CODE:\s*-1\s*$", text, re.MULTILINE))
if not (ok_summary or (instr_code_ok and passed_status > 0)):
    print("ERROR: Instrumentation did not report a passing completion summary", file=sys.stderr)
    sys.exit(1)
print(f"  [OK] Instrumentation tests passed (status_0_count={passed_status}, ok_summary={ok_summary})")
PY
elif [[ "$RUN_CONNECTED_TESTS" -eq 1 ]]; then
  if [[ -z "$GRADLE_VARIANT" ]]; then
    case "$DEVICE_ABI" in
      x86_64) GRADLE_VARIANT="X86_64Debug" ;;
      arm64-v8a) GRADLE_VARIANT="Arm64Debug" ;;
      x86) GRADLE_VARIANT="X86Debug" ;;
      armeabi-v7a) GRADLE_VARIANT="ArmDebug" ;;
      *) GRADLE_VARIANT="UniversalDebug" ;;
    esac
  fi
  GRADLE_ARGS=(":app:connected${GRADLE_VARIANT}AndroidTest" "--console=plain")
  if [[ "$SKIP_RUST_BUILD" -eq 1 ]]; then
    case "$GRADLE_VARIANT" in
      X86_64Debug) GRADLE_ARGS+=("-x" "rustBuildX86_64Debug") ;;
      Arm64Debug) GRADLE_ARGS+=("-x" "rustBuildArm64Debug") ;;
      X86Debug) GRADLE_ARGS+=("-x" "rustBuildX86Debug") ;;
      ArmDebug) GRADLE_ARGS+=("-x" "rustBuildArmDebug") ;;
      UniversalDebug) GRADLE_ARGS+=("-x" "rustBuildUniversalDebug") ;;
    esac
  fi
  echo "==> [emulator-smoke] Running Gradle ${GRADLE_ARGS[*]}"
  (cd "$ANDROID_DIR" && ./gradlew "${GRADLE_ARGS[@]}")
fi

if [[ -z "$(adb shell pm path "$PACKAGE" 2>/dev/null | tr -d '\r\n' || true)" ]]; then
  echo "ERROR: Package $PACKAGE is not installed on the target device (pass --apk <path>)" >&2
  exit 1
fi

if [[ "${API_LEVEL:-0}" -ge 33 ]]; then
  adb shell pm grant "$PACKAGE" android.permission.POST_NOTIFICATIONS >/dev/null 2>&1 || true
fi

echo "==> [emulator-smoke] Cold-launching ${PACKAGE}/${ACTIVITY}..."
adb shell am force-stop "$PACKAGE" >/dev/null 2>&1 || true
START_OUT="$(adb shell am start -W -n "${PACKAGE}/${ACTIVITY}" 2>&1)"
printf '%s\n' "$START_OUT"
if printf '%s\n' "$START_OUT" | grep -qE '^Error|does not exist'; then
  echo "ERROR: Failed to launch ${PACKAGE}/${ACTIVITY}" >&2
  exit 1
fi

echo "  [WAIT] Letting app & embedded Rust core settle for ${SETTLE_SECONDS}s..."
sleep "$SETTLE_SECONDS"

APP_PID="$(adb shell pidof "$PACKAGE" 2>/dev/null | tr -d '\r\n' | awk '{print $1}' || true)"
if [[ -z "$APP_PID" ]]; then
  echo "ERROR: Process $PACKAGE is NOT alive after launch!" >&2
  exit 1
fi
record_pid "$APP_PID"
echo "  [OK] Process alive: $PACKAGE (pid=$APP_PID)"

adb shell dumpsys activity top > "$ARTIFACT_DIR/activity-top.txt" 2>&1 || true

if [[ "$SKIP_SPLASH_CHECK" -eq 0 ]]; then
  echo "==> [emulator-smoke] Waiting up to ${SPLASH_TIMEOUT}s for splash screen to exit..."
  SPLASH_DEADLINE=$((SECONDS + SPLASH_TIMEOUT))
  SPLASH_PASSED=0
  SPLASH_DIAG=""
  while true; do
    capture_ui_dump "window-dump-portrait.xml"
    DUMP_FILE="$ARTIFACT_DIR/window-dump-portrait.xml"
    # 模拟器系统应用（如 Pixel Launcher / System UI）偶发无响应弹窗会盖住本应用；
    # 使用 XML 解析准确识别（兼容 API 34+ 弯引号 isn’t / &#39;），点「Close app」清掉非本应用弹窗后重新检测。
    if [[ "${ANR_DISMISSED:-0}" -lt 8 ]]; then
      ANR_ACTION="$(python3 - "$DUMP_FILE" <<'PY'
import pathlib, re, sys, xml.etree.ElementTree as ET
p = pathlib.Path(sys.argv[1])
if not p.is_file():
    sys.exit(0)
try:
    root = ET.fromstring(p.read_text(encoding="utf-8", errors="replace"))
except ET.ParseError:
    sys.exit(0)
texts = [n.attrib.get("text", "").strip() for n in root.iter("node") if n.attrib.get("text", "").strip()]
title = next((t for t in texts if "responding" in t.lower() or "无响应" in t), "")
if not title:
    sys.exit(0)
if "Tieba Prime" in title or "贴吧 Prime" in title:
    sys.exit(0)
target = None
for rid in ("android:id/aerr_close", "android:id/aerr_wait"):
    for n in root.iter("node"):
        if n.attrib.get("resource-id") == rid:
            target = n
            break
    if target is not None:
        break
if target is None:
    for label in ("Close app", "Wait", "关闭应用", "等待"):
        for n in root.iter("node"):
            if n.attrib.get("text", "").strip().lower() == label.lower():
                target = n
                break
        if target is not None:
            break
bounds = target.attrib.get("bounds", "") if target is not None else ""
m = re.match(r"\[(\d+),(\d+)\]\[(\d+),(\d+)\]", bounds)
if m:
    x1, y1, x2, y2 = map(int, m.groups())
    print(f"TAP:{(x1+x2)//2}:{(y1+y2)//2}:{title}")
else:
    print(f"BACK:0:0:{title}")
PY
)"
      if [[ -n "$ANR_ACTION" ]]; then
        IFS=: read -r ACT AX AY ATITLE <<<"$ANR_ACTION"
        echo "  [INFO] 检测到模拟器系统应用无响应弹窗（${ATITLE}），执行 ${ACT} 清理后重新检测"
        if [[ "$ACT" == "TAP" ]]; then
          adb shell input tap "$AX" "$AY" >/dev/null 2>&1 || true
        else
          adb shell input keyevent KEYCODE_BACK >/dev/null 2>&1 || true
        fi
        ANR_DISMISSED=$(( ${ANR_DISMISSED:-0} + 1 ))
        SPLASH_DEADLINE=$(( SPLASH_DEADLINE + 8 ))
        sleep 2
        adb shell am start -W -n "${PACKAGE}/${ACTIVITY}" >/dev/null 2>&1 || true
        sleep 2
        continue
      fi
    fi
    CHECK_OUT="$(python3 - "$DUMP_FILE" "$PACKAGE" <<'PY'
import pathlib
import sys
import xml.etree.ElementTree as ET

dump_path = pathlib.Path(sys.argv[1])
package = sys.argv[2]
if not dump_path.is_file():
    print("MISSING")
    sys.exit(0)

try:
    root = ET.fromstring(dump_path.read_text(encoding="utf-8", errors="replace"))
except ET.ParseError as exc:
    print(f"PARSE_ERROR:{exc}")
    sys.exit(0)

texts = []
app_nodes = 0
for node in root.iter("node"):
    if node.attrib.get("package", "") == package:
        app_nodes += 1
    text = node.attrib.get("text", "").strip()
    desc = node.attrib.get("content-desc", "").strip()
    if text:
        texts.append(text)
    elif desc:
        texts.append(desc)

joined = " | ".join(texts[:20])
if any("正在准备本地服务" in t for t in texts):
    print(f"SPLASH:{joined}")
elif app_nodes == 0:
    print(f"NO_APP_NODES:{joined}")
elif not texts:
    print("EMPTY_UI")
else:
    print(f"READY:{joined}")
PY
)"
    SPLASH_DIAG="$CHECK_OUT"
    if [[ "$CHECK_OUT" == READY:* ]]; then
      SPLASH_PASSED=1
      echo "  [OK] Splash exited; UI rendered (${CHECK_OUT#READY:})"
      break
    fi
    if [[ "$SECONDS" -ge "$SPLASH_DEADLINE" ]]; then
      break
    fi
    sleep 2
  done

  capture_screenshot "01-launch-portrait.png"
  if [[ "$SPLASH_PASSED" -ne 1 ]]; then
    echo "ERROR: App failed splash-exit check after ${SPLASH_TIMEOUT}s (last_state=$SPLASH_DIAG)" >&2
    if [[ -f "$ARTIFACT_DIR/window-dump-portrait.xml" ]]; then
      echo "--- UI hierarchy dump ($ARTIFACT_DIR/window-dump-portrait.xml) ---" >&2
      cat "$ARTIFACT_DIR/window-dump-portrait.xml" >&2 || true
      echo "" >&2
    fi
    exit 1
  fi
else
  echo "  [WARN] --skip-splash-check set; skipping splash exit enforcement"
  capture_screenshot "01-launch-portrait.png"
  capture_ui_dump "window-dump-portrait.xml"
fi

# Soft keyboard / input interaction exercise
echo "==> [emulator-smoke] Exercising touch + text input + IME check..."
DISPLAY_SIZE="$(adb shell wm size 2>/dev/null | grep -oE '[0-9]+x[0-9]+' | tail -n 1 || echo "1080x1920")"
DISP_W="${DISPLAY_SIZE%x*}"
DISP_H="${DISPLAY_SIZE#*x}"
TAP_X=$((DISP_W / 2))
TAP_Y=$((DISP_H / 2))
adb shell input tap "$TAP_X" "$TAP_Y" >/dev/null 2>&1 || true
sleep 1
adb shell dumpsys input_method > "$ARTIFACT_DIR/input-method.txt" 2>&1 || true
adb shell input text "tieba" >/dev/null 2>&1 || true
for _ in 1 2 3 4 5; do
  adb shell input keyevent KEYCODE_DEL >/dev/null 2>&1 || true
done
if grep -q 'mInputShown=true' "$ARTIFACT_DIR/input-method.txt" 2>/dev/null; then
  adb shell input keyevent KEYCODE_BACK >/dev/null 2>&1 || true
  sleep 1
fi

CUR_PID="$(adb shell pidof "$PACKAGE" 2>/dev/null | tr -d '\r\n' | awk '{print $1}' || true)"
if [[ -z "$CUR_PID" ]]; then
  echo "ERROR: Process $PACKAGE died after input/IME interaction!" >&2
  exit 1
fi
record_pid "$CUR_PID"

# Orientation change exercise
echo "==> [emulator-smoke] Exercising screen rotation (landscape -> portrait)..."
ORIG_ACCEL_ROT="$(adb shell settings get system accelerometer_rotation 2>/dev/null | tr -d '\r\n' || true)"
ORIG_USER_ROT="$(adb shell settings get system user_rotation 2>/dev/null | tr -d '\r\n' || true)"
ROTATION_CHANGED=1

adb shell settings put system accelerometer_rotation 0 >/dev/null 2>&1 || true
adb shell settings put system user_rotation 1 >/dev/null 2>&1 || true
sleep 3
ROT_PID="$(adb shell pidof "$PACKAGE" 2>/dev/null | tr -d '\r\n' | awk '{print $1}' || true)"
if [[ -z "$ROT_PID" ]]; then
  echo "ERROR: Process $PACKAGE died during landscape rotation!" >&2
  exit 1
fi
record_pid "$ROT_PID"
capture_screenshot "02-rotated-landscape.png"
capture_ui_dump "window-dump-landscape.xml"

adb shell settings put system user_rotation 0 >/dev/null 2>&1 || true
sleep 3
RESTORED_PID="$(adb shell pidof "$PACKAGE" 2>/dev/null | tr -d '\r\n' | awk '{print $1}' || true)"
if [[ -z "$RESTORED_PID" ]]; then
  echo "ERROR: Process $PACKAGE died returning to portrait!" >&2
  exit 1
fi
record_pid "$RESTORED_PID"
capture_screenshot "03-restored-portrait.png"

# Warm deep-link intent smoke test
echo "==> [emulator-smoke] Exercising tiebaprime://open warm deep-link intent..."
adb shell am start -W -a android.intent.action.VIEW -d "tiebaprime://open?tab=home" "$PACKAGE" >/dev/null 2>&1 || true
sleep 2
DL_PID="$(adb shell pidof "$PACKAGE" 2>/dev/null | tr -d '\r\n' | awk '{print $1}' || true)"
if [[ -z "$DL_PID" ]]; then
  echo "ERROR: Process $PACKAGE died after deep-link launch!" >&2
  exit 1
fi
record_pid "$DL_PID"
capture_screenshot "04-after-input-and-deeplink.png"
adb shell dumpsys meminfo "$PACKAGE" > "$ARTIFACT_DIR/meminfo.txt" 2>&1 || true

# Pull on-device instrumentation artifacts if present
DEVICE_ARTIFACTS="/sdcard/Android/data/${PACKAGE}/files/test-artifacts"
if adb shell "[ -d '$DEVICE_ARTIFACTS' ]" >/dev/null 2>&1; then
  mkdir -p "$ARTIFACT_DIR/device-test-artifacts"
  adb pull "$DEVICE_ARTIFACTS/." "$ARTIFACT_DIR/device-test-artifacts/" >/dev/null 2>&1 || true
  echo "  [ARTIFACT] Pulled device test artifacts to $ARTIFACT_DIR/device-test-artifacts/"
fi

# Strict logcat crash / JNI / R8 / ANR audit
echo "==> [emulator-smoke] Auditing logcat for crashes, JNI errors, R8 linkage issues, and ANRs..."
adb logcat -d -v threadtime > "$ARTIFACT_DIR/logcat-full.txt"

python3 - "$ARTIFACT_DIR/logcat-full.txt" "$ARTIFACT_DIR/logcat-errors.txt" "$OBSERVED_PIDS_FILE" "$PACKAGE" <<'PY'
import pathlib
import re
import sys

log_path = pathlib.Path(sys.argv[1])
err_path = pathlib.Path(sys.argv[2])
pids_path = pathlib.Path(sys.argv[3])
package = sys.argv[4]

observed_pids = {
    line.strip()
    for line in pids_path.read_text(encoding="utf-8", errors="replace").splitlines()
    if line.strip().isdigit()
}
lines = log_path.read_text(encoding="utf-8", errors="replace").splitlines()

pid_re = re.compile(r"^\d{2}-\d{2}\s+\d{2}:\d{2}:\d{2}\.\d+\s+(\d+)\s+\d+\s+[VDIWEFA]\s+")
app_token_re = re.compile(
    rf"({re.escape(package)}|libtieba_prime_mobile_lib|tieba_prime|TiebaPatrolService|TiebaPrime|app\.tauri)",
    re.IGNORECASE,
)

tauri_console_re = re.compile(r"\bE\s+Tauri/Console\s*:", re.IGNORECASE)
js_error_re = re.compile(
    r"(Uncaught\s+(?:SyntaxError|TypeError|ReferenceError)|DOMException|Unhandled\s+promise\s+rejection|Uncaught\s+\(in\s+promise\))",
    re.IGNORECASE,
)

fatal_blocks = []
findings = []

i = 0
while i < len(lines):
    line = lines[i]
    m = pid_re.match(line)
    pid = m.group(1) if m else ""
    in_app_pid = pid in observed_pids

    if "FATAL EXCEPTION" in line:
        block = [line]
        j = i + 1
        while j < len(lines) and j < i + 40:
            nxt = lines[j]
            nm = pid_re.match(nxt)
            if nm and nm.group(1) != pid:
                break
            block.append(nxt)
            j += 1
        block_text = "\n".join(block)
        if in_app_pid or package in block_text or "tieba_prime" in block_text.lower():
            fatal_blocks.append(block_text)
        i = j
        continue

    if f"ANR in {package}" in line:
        findings.append(line)
    elif ("Fatal signal" in line or "FATAL SIGNAL" in line) and (in_app_pid or app_token_re.search(line)):
        findings.append(line)
    elif "UnsatisfiedLinkError" in line and (in_app_pid or app_token_re.search(line)):
        findings.append(line)
    elif (
        "ForegroundServiceDidNotStartInTimeException" in line
        or "ForegroundServiceStartNotAllowedException" in line
    ) and (in_app_pid or app_token_re.search(line)):
        findings.append(line)
    elif (
        "NoSuchMethodError" in line
        or "NoSuchFieldError" in line
        or "ClassNotFoundException" in line
    ) and (in_app_pid or app_token_re.search(line)):
        findings.append(line)
    elif "panicked at" in line and (in_app_pid or app_token_re.search(line)):
        findings.append(line)
    elif tauri_console_re.search(line) and js_error_re.search(line):
        findings.append(line)
    i += 1

report_parts = []
report_parts.extend(fatal_blocks)
report_parts.extend(findings)
err_path.write_text("\n\n".join(report_parts) + ("\n" if report_parts else ""), encoding="utf-8")

if report_parts:
    print(
        "ERROR: Detected fatal crash, JNI error, R8 linkage error, panic, ANR, or JS uncaught exception in logcat:",
        file=sys.stderr,
    )
    for item in report_parts[:20]:
        print("---", file=sys.stderr)
        print(item, file=sys.stderr)
    sys.exit(1)

print(
    f"  [OK] Logcat clean for {package} "
    f"(checked {len(lines)} lines, observed_pids={sorted(observed_pids)})"
)
PY

echo "✅ Android emulator smoke check passed for $PACKAGE (artifacts: $ARTIFACT_DIR)"
