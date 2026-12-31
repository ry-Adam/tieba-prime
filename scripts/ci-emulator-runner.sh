#!/usr/bin/env bash
set -euo pipefail

# Executed inside reactivecircus/android-emulator-runner@v2 `script:`.
# Extracted from inline YAML so every line runs under a single bash shell
# with `set -euo pipefail` (the runner action splits inline scripts into
# separate `sh -c` calls under dash, breaking pipefail and shell variables).

mkdir -p artifacts/androidTest-device artifacts/emulator-debug artifacts/emulator-release

echo "=== [1/3] Gradle connectedX86_64DebugAndroidTest ==="
CONNECTED_RC=0
(
  cd apps/mobile/src-tauri/gen/android
  ./gradlew :app:connectedX86_64DebugAndroidTest \
    -x rustBuildX86_64Debug \
    -Pandroid.injected.androidTest.leaveApksInstalledAfterRun=true \
    --console=plain
) || CONNECTED_RC=$?
if [ "$CONNECTED_RC" -ne 0 ]; then
  echo "--- Instrumented Test Failure Details ---"
  python3 - <<'PY' || true
import glob, xml.etree.ElementTree as ET
for p in sorted(glob.glob("apps/mobile/src-tauri/gen/android/app/build/outputs/androidTest-results/connected/**/TEST-*.xml", recursive=True)):
    root = ET.parse(p).getroot()
    for tc in root.findall("testcase"):
        for f in tc.findall("failure"):
            print(f"[FAIL] {tc.attrib.get('classname')}#{tc.attrib.get('name')}")
            print((f.text or "").strip()[:1500])
PY
fi
adb pull /sdcard/Android/data/com.tiebaprime.app/files/test-artifacts/. artifacts/androidTest-device/ >/dev/null 2>&1 || true

echo "=== [2/3] Smoke test on x86_64 Debug APK ==="
DEBUG_SMOKE_RC=0
bash scripts/ci-android-emulator-smoke.sh \
  --apk apps/mobile/src-tauri/gen/android/app/build/outputs/apk/x86_64/debug/app-x86_64-debug.apk \
  --expected-abi x86_64 \
  --artifact-dir artifacts/emulator-debug || DEBUG_SMOKE_RC=$?

echo "=== [3/3] Smoke test on x86_64 R8 Release APK ==="
RELEASE_SMOKE_RC=0
bash scripts/ci-android-emulator-smoke.sh \
  --uninstall-first \
  --apk emulator-apks/TiebaPrime-x86_64-release.apk \
  --expected-abi x86_64 \
  --artifact-dir artifacts/emulator-release || RELEASE_SMOKE_RC=$?

echo "=== Summary ==="
echo "  connectedX86_64DebugAndroidTest: rc=${CONNECTED_RC}"
echo "  debug smoke check:               rc=${DEBUG_SMOKE_RC}"
echo "  R8 release smoke check:          rc=${RELEASE_SMOKE_RC}"

if [ "$CONNECTED_RC" -ne 0 ] || [ "$DEBUG_SMOKE_RC" -ne 0 ] || [ "$RELEASE_SMOKE_RC" -ne 0 ]; then
  exit 1
fi
