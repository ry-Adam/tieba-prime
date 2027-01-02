#!/usr/bin/env bash
set -euo pipefail

export PATH="$HOME/.cargo/bin:$HOME/.local/bin:$PATH"

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
MOBILE_DIR="$ROOT_DIR/apps/mobile"
TAURI_DIR="$MOBILE_DIR/src-tauri"
MANIFEST_PATH="$TAURI_DIR/Cargo.toml"
PLUGIN_DIR="$MOBILE_DIR/android-plugin"
DIST_DIR="$MOBILE_DIR/dist"
ANDROID_ARCH="${ANDROID_TARGET:-arm64}"
OUT_APK="$DIST_DIR/TiebaPrime-arm64.apk"

CHECK_ONLY=0
SYNC_ONLY=0
INSTALL_DEPS=0
BUILD_PROFILE="release"
ALLOW_DEV_SIGNING="${TIEBA_PRIME_ALLOW_DEV_SIGNING:-0}"
REQUIRED_TARGET="aarch64-linux-android"
TAURI_TARGET="aarch64"
APK_MATCH_RE="universal|arm64|aarch64"
RECOMMENDED_NDK="27.2.12479018"
PINNED_TAURI_CLI="@tauri-apps/cli@2.13.1"

# 校验 PINNED_TAURI_CLI 与 apps/mobile/src-tauri/Cargo.lock 中的 tauri 版本严格一致
LOCK_TAURI_VERSION="$(python3 - "$TAURI_DIR/Cargo.lock" <<'PY'
import pathlib, re, sys
text = pathlib.Path(sys.argv[1]).read_text(encoding="utf-8")
m = re.search(r'(?ms)^\[\[package\]\]\s+name = "tauri"\s+version = "([^"]+)"', text)
if not m:
    raise SystemExit("ERROR: 未在 Cargo.lock 中找到 tauri 包版本")
print(m.group(1))
PY
)"
PINNED_TAURI_VERSION="${PINNED_TAURI_CLI##*@}"
if [[ "$LOCK_TAURI_VERSION" != "$PINNED_TAURI_VERSION" ]]; then
  echo "ERROR: PINNED_TAURI_CLI ($PINNED_TAURI_CLI) 与 Cargo.lock tauri ($LOCK_TAURI_VERSION) 不一致！" >&2
  echo "       请同步更新 scripts/build-android.sh 中的 PINNED_TAURI_CLI 为 @tauri-apps/cli@${LOCK_TAURI_VERSION}" >&2
  exit 1
fi

usage() {
  cat <<'EOF'
用法: bash scripts/build-android.sh [选项]

选项:
  --check-only         仅检测本机 Android/Rust 工具链并运行 Rust 编译检查（不打包 APK）
  --sync-only          仅将 android-plugin/（含 res/androidTest/Manifest/build.gradle.kts）幂等同步至 gen/android/
  --install-deps       自动安装缺失的 rustup target、Android NDK 与 cargo-tauri
  --debug              打包调试版 APK
  --release            打包发布版 APK（默认）
  --target <arch>      目标架构: arm64（默认）| armv7 | x86_64
  --allow-dev-signing  允许在未提供 TIEBA_PRIME_KEYSTORE_PATH 时于 release 模式使用本地自签名密钥
  -h, --help           显示帮助
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --check-only)
      CHECK_ONLY=1
      shift
      ;;
    --sync-only)
      SYNC_ONLY=1
      shift
      ;;
    --install-deps)
      INSTALL_DEPS=1
      shift
      ;;
    --debug)
      BUILD_PROFILE="debug"
      shift
      ;;
    --release)
      BUILD_PROFILE="release"
      shift
      ;;
    --target)
      ANDROID_ARCH="${2:-}"
      if [[ -z "$ANDROID_ARCH" ]]; then
        echo "错误: --target 缺少架构参数（支持 arm64 / armv7 / x86_64）" >&2
        exit 1
      fi
      shift 2
      ;;
    --allow-dev-signing)
      ALLOW_DEV_SIGNING=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "未知参数: $1" >&2
      usage
      exit 1
      ;;
  esac
done

case "$ANDROID_ARCH" in
  arm64|aarch64|arm64-v8a)
    ANDROID_ARCH="arm64"
    REQUIRED_TARGET="aarch64-linux-android"
    TAURI_TARGET="aarch64"
    APK_MATCH_RE="universal|arm64|aarch64"
    ;;
  armv7|armv7a|armeabi-v7a)
    ANDROID_ARCH="armv7"
    REQUIRED_TARGET="armv7-linux-androideabi"
    TAURI_TARGET="armv7"
    APK_MATCH_RE="universal|armeabi-v7a|armv7"
    ;;
  x86_64|x64)
    ANDROID_ARCH="x86_64"
    REQUIRED_TARGET="x86_64-linux-android"
    TAURI_TARGET="x86_64"
    APK_MATCH_RE="universal|x86_64"
    ;;
  *)
    echo "错误: 不支持的 Android 架构 '$ANDROID_ARCH'（仅支持 arm64 / armv7 / x86_64）" >&2
    exit 1
    ;;
esac
OUT_APK="$DIST_DIR/TiebaPrime-${ANDROID_ARCH}.apk"

if [[ "$SYNC_ONLY" -eq 0 ]]; then
echo "==> [1/6] 检测本机 Android SDK / NDK / Java / Rust 环境"

# 1. ANDROID_HOME
export ANDROID_HOME="${ANDROID_HOME:-$HOME/Android/Sdk}"
export ANDROID_SDK_ROOT="${ANDROID_SDK_ROOT:-$ANDROID_HOME}"

MISSING_ITEMS=()

if [[ -d "$ANDROID_HOME" ]]; then
  echo "  [OK] ANDROID_HOME: $ANDROID_HOME"
else
  echo "  [MISS] ANDROID_HOME 不存在: $ANDROID_HOME"
  MISSING_ITEMS+=("android-sdk")
fi

# 2. build-tools / platform-tools / platforms
if [[ -d "$ANDROID_HOME/platform-tools" && -x "$ANDROID_HOME/platform-tools/adb" ]]; then
  echo "  [OK] platform-tools 已安装"
else
  echo "  [MISS] 缺少 platform-tools"
  MISSING_ITEMS+=("platform-tools")
fi

find_android_build_tool() {
  local tool="$1"
  local candidate=""
  if [[ -d "$ANDROID_HOME/build-tools" ]]; then
    local ver
    while IFS= read -r ver; do
      if [[ -x "$ANDROID_HOME/build-tools/$ver/$tool" ]]; then
        candidate="$ANDROID_HOME/build-tools/$ver/$tool"
        break
      fi
    done < <(ls -1 "$ANDROID_HOME/build-tools" 2>/dev/null | sort -Vr)
  fi
  if [[ -n "$candidate" ]]; then
    echo "$candidate"
  elif command -v "$tool" >/dev/null 2>&1; then
    command -v "$tool"
  fi
}

if [[ -d "$ANDROID_HOME/build-tools" ]] && [[ -n "$(ls -A "$ANDROID_HOME/build-tools" 2>/dev/null || true)" ]]; then
  echo "  [OK] build-tools: $(ls "$ANDROID_HOME/build-tools" | sort -V | tail -n 1)"
else
  echo "  [MISS] 缺少 build-tools"
  MISSING_ITEMS+=("build-tools")
fi

ZIPALIGN_BIN="$(find_android_build_tool zipalign || true)"
APKSIGNER_BIN="$(find_android_build_tool apksigner || true)"
KEYTOOL_BIN="$(command -v keytool 2>/dev/null || true)"

if [[ -n "$ZIPALIGN_BIN" ]]; then
  echo "  [OK] zipalign: $ZIPALIGN_BIN"
else
  echo "  [MISS] 缺少 zipalign（APK 对齐硬门禁必需，请安装 Android build-tools）"
  MISSING_ITEMS+=("zipalign")
fi

if [[ -n "$APKSIGNER_BIN" ]]; then
  echo "  [OK] apksigner: $APKSIGNER_BIN"
else
  echo "  [MISS] 缺少 apksigner（APK 签名校验硬门禁必需）"
  MISSING_ITEMS+=("apksigner")
fi

if [[ -n "$KEYTOOL_BIN" ]]; then
  echo "  [OK] keytool: $KEYTOOL_BIN"
else
  echo "  [WARN] 未检测到 keytool（未提供 TIEBA_PRIME_KEYSTORE_PATH 时无法自动生成开发签名密钥）"
fi

if [[ -d "$ANDROID_HOME/platforms" ]] && [[ -n "$(ls -A "$ANDROID_HOME/platforms" 2>/dev/null || true)" ]]; then
  echo "  [OK] platforms: $(ls "$ANDROID_HOME/platforms" | sort -V | tr '\n' ' ')"
else
  echo "  [MISS] 缺少 platforms"
  MISSING_ITEMS+=("platforms")
fi

# 3. NDK
if [[ -z "${NDK_HOME:-}" ]] && [[ -d "$ANDROID_HOME/ndk" ]]; then
  LATEST_NDK="$(ls "$ANDROID_HOME/ndk" 2>/dev/null | sort -V | tail -n 1 || true)"
  if [[ -n "$LATEST_NDK" ]]; then
    export NDK_HOME="$ANDROID_HOME/ndk/$LATEST_NDK"
  fi
fi

if [[ -n "${NDK_HOME:-}" && -d "$NDK_HOME" ]]; then
  echo "  [OK] NDK_HOME: $NDK_HOME"
else
  echo "  [MISS] 未检测到 Android NDK（预期位于 $ANDROID_HOME/ndk/<version>）"
  MISSING_ITEMS+=("ndk")
fi

# 4. Java
if command -v java >/dev/null 2>&1; then
  JAVA_VER="$(java -version 2>&1 | head -n 1)"
  echo "  [OK] Java: $JAVA_VER"
  if [[ -z "${JAVA_HOME:-}" ]]; then
    JAVA_BIN="$(readlink -f "$(command -v java)")"
    export JAVA_HOME="$(cd "$(dirname "$JAVA_BIN")/.." && pwd)"
  fi
else
  echo "  [MISS] 未检测到 Java（建议 OpenJDK 17+）"
  MISSING_ITEMS+=("java")
fi

# 5. Rust & target
if command -v rustup >/dev/null 2>&1 && command -v cargo >/dev/null 2>&1; then
  echo "  [OK] Rust: $(rustc --version)"
else
  echo "  [MISS] 未检测到 rustup/cargo"
  MISSING_ITEMS+=("rust")
fi

HAS_ANDROID_TARGET=0
if command -v rustup >/dev/null 2>&1; then
  if rustup target list --installed | grep -qx "$REQUIRED_TARGET"; then
    echo "  [OK] Rust target: $REQUIRED_TARGET"
    HAS_ANDROID_TARGET=1
  else
    echo "  [MISS] Rust target 缺少: $REQUIRED_TARGET"
    MISSING_ITEMS+=("rust-target")
  fi
fi

# 6. cargo-tauri / npx @tauri-apps/cli (strictly aligned with Cargo.lock)
HAS_TAURI_CLI=0
TAURI_CMD=()
extract_tauri_cli_version() {
  local raw="$1"
  printf '%s\n' "$raw" | grep -Eo '[0-9]+\.[0-9]+\.[0-9]+' | head -n 1 || true
}
if [[ "${FORCE_PINNED_TAURI_CLI:-0}" != "1" ]] && cargo tauri --version >/dev/null 2>&1; then
  CLI_RAW="$(cargo tauri --version)"
  CLI_VER="$(extract_tauri_cli_version "$CLI_RAW")"
  if [[ "$CLI_VER" == "$LOCK_TAURI_VERSION" ]]; then
    echo "  [OK] Tauri CLI: $CLI_RAW"
    TAURI_CMD=(cargo tauri)
    HAS_TAURI_CLI=1
  else
    echo "  [WARN] 预装 cargo tauri 版本 ($CLI_RAW) 与 Cargo.lock ($LOCK_TAURI_VERSION) 不一致，将回退至 npx --yes ${PINNED_TAURI_CLI}" >&2
  fi
fi
if [[ "$HAS_TAURI_CLI" -eq 0 && "${FORCE_PINNED_TAURI_CLI:-0}" != "1" && -x "$ROOT_DIR/node_modules/.bin/tauri" ]]; then
  CLI_RAW="$("$ROOT_DIR/node_modules/.bin/tauri" --version)"
  CLI_VER="$(extract_tauri_cli_version "$CLI_RAW")"
  if [[ "$CLI_VER" == "$LOCK_TAURI_VERSION" ]]; then
    echo "  [OK] Tauri CLI (local npm): $CLI_RAW"
    TAURI_CMD=("$ROOT_DIR/node_modules/.bin/tauri")
    HAS_TAURI_CLI=1
  else
    echo "  [WARN] 本地 npm tauri 版本 ($CLI_RAW) 与 Cargo.lock ($LOCK_TAURI_VERSION) 不一致，将回退至 npx --yes ${PINNED_TAURI_CLI}" >&2
  fi
fi
if [[ "$HAS_TAURI_CLI" -eq 0 ]]; then
  if command -v npx >/dev/null 2>&1; then
    echo "  [OK] Tauri CLI: 将通过 npx --yes ${PINNED_TAURI_CLI} 调用"
    TAURI_CMD=(npx --yes "$PINNED_TAURI_CLI")
    HAS_TAURI_CLI=1
  else
    echo "  [MISS] 未检测到匹配版本 (${LOCK_TAURI_VERSION}) 的 cargo-tauri CLI 或 npx"
    MISSING_ITEMS+=("tauri-cli")
  fi
fi

# 可选自动安装缺失依赖
if [[ "$INSTALL_DEPS" -eq 1 ]]; then
  echo "==> 自动安装缺失的 Android 构建依赖"
  if [[ "$HAS_ANDROID_TARGET" -eq 0 ]] && command -v rustup >/dev/null 2>&1; then
    rustup target add "$REQUIRED_TARGET"
    HAS_ANDROID_TARGET=1
  fi
  if [[ -z "${NDK_HOME:-}" || ! -d "$NDK_HOME" ]]; then
    SDKMANAGER="$(find "$ANDROID_HOME/cmdline-tools" -name sdkmanager -type f 2>/dev/null | head -n 1 || true)"
    if [[ -n "$SDKMANAGER" ]]; then
      yes | "$SDKMANAGER" --licenses >/dev/null || true
      "$SDKMANAGER" "ndk;${RECOMMENDED_NDK}"
      export NDK_HOME="$ANDROID_HOME/ndk/${RECOMMENDED_NDK}"
    else
      echo "  [ERROR] 未找到 sdkmanager，无法自动安装 NDK，请手动安装到 $ANDROID_HOME/ndk/" >&2
      exit 1
    fi
  fi
  if [[ "$HAS_TAURI_CLI" -eq 0 ]]; then
    cargo install tauri-cli --version "=${LOCK_TAURI_VERSION}" --locked
    HAS_TAURI_CLI=1
  fi
fi

print_install_hints() {
  echo ""
  echo "检测到缺少以下打包组件，可运行提示命令安装（或加 --install-deps 一键安装）："
  if [[ "$HAS_ANDROID_TARGET" -eq 0 ]]; then
    echo "  - Rust ARM64 目标: rustup target add $REQUIRED_TARGET"
  fi
  if [[ -z "${NDK_HOME:-}" || ! -d "$NDK_HOME" ]]; then
    SDKMANAGER="$(find "$ANDROID_HOME/cmdline-tools" -name sdkmanager -type f 2>/dev/null | head -n 1 || true)"
    if [[ -n "$SDKMANAGER" ]]; then
      echo "  - Android NDK:     \"$SDKMANAGER\" \"ndk;${RECOMMENDED_NDK}\""
    else
      echo "  - Android NDK:     请先安装 Android cmdline-tools 并安装 ndk;${RECOMMENDED_NDK}"
    fi
  fi
  if [[ "$HAS_TAURI_CLI" -eq 0 ]]; then
    echo "  - Tauri CLI:       cargo install tauri-cli --version '=${LOCK_TAURI_VERSION}' --locked（或安装 Node.js/npx 自动使用 ${PINNED_TAURI_CLI}）"
  fi
  echo ""
}

echo "==> [2/6] 检查移动端 Rust 壳与共享核心链接（host cargo check）"
cargo check --manifest-path "$MANIFEST_PATH"

if [[ "$CHECK_ONLY" -eq 1 ]]; then
  echo "==> [3/6] Check-only 模式：检查是否具备 ARM64 交叉编译条件"
  if [[ "$HAS_ANDROID_TARGET" -eq 1 && -n "${NDK_HOME:-}" && -d "$NDK_HOME" ]]; then
    NDK_BIN="$(find "$NDK_HOME/toolchains/llvm/prebuilt" -maxdepth 2 -type d -name bin 2>/dev/null | head -n 1 || true)"
    if [[ -n "$NDK_BIN" ]]; then
      CC_BIN="$(ls "$NDK_BIN"/aarch64-linux-android*-clang 2>/dev/null | sort -V | tail -n 1 || true)"
      AR_BIN="$NDK_BIN/llvm-ar"
      if [[ -n "$CC_BIN" && -x "$AR_BIN" ]]; then
        echo "  [INFO] 使用 NDK 链接器执行 Android ARM64 cargo check..."
        CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$CC_BIN" \
        CC_aarch64_linux_android="$CC_BIN" \
        AR_aarch64_linux_android="$AR_BIN" \
          cargo check --manifest-path "$MANIFEST_PATH" --target "$REQUIRED_TARGET"
      fi
    fi
  else
    echo "  [SKIP] 本机尚未安装 Android NDK，已跳过 $REQUIRED_TARGET 交叉编译检查"
    print_install_hints
  fi
  echo "✅ Android 移动端壳 check-only 检查完成！"
  exit 0
fi

# 完整 APK 打包前检查必需工具
if [[ "$HAS_ANDROID_TARGET" -eq 0 || -z "${NDK_HOME:-}" || ! -d "$NDK_HOME" || "$HAS_TAURI_CLI" -eq 0 ]]; then
  print_install_hints
  echo "ERROR: 缺少完整打包 APK 所需依赖，请先安装后重试。" >&2
  exit 1
fi

if [[ -z "$ZIPALIGN_BIN" ]]; then
  echo "ERROR: 缺少 zipalign（请安装 Android build-tools 后重试；拒绝输出未对齐的 APK）。" >&2
  exit 1
fi

if [[ -z "$APKSIGNER_BIN" ]]; then
  echo "ERROR: 缺少 apksigner（请安装 Android build-tools 后重试；拒绝输出未校验签名的 APK）。" >&2
  exit 1
fi

# 预先校验并规范化外部签名密钥路径（避免 cd "$TAURI_DIR" 后相对路径失效）
SIGNING_MODE="dev-self-signed"
RESOLVED_KEYSTORE_PATH=""
if [[ -n "${TIEBA_PRIME_KEYSTORE_PATH:-}" ]]; then
  if [[ "$TIEBA_PRIME_KEYSTORE_PATH" == /* ]]; then
    RESOLVED_KEYSTORE_PATH="$TIEBA_PRIME_KEYSTORE_PATH"
  else
    RESOLVED_KEYSTORE_PATH="$PWD/$TIEBA_PRIME_KEYSTORE_PATH"
  fi
  if [[ ! -f "$RESOLVED_KEYSTORE_PATH" ]]; then
    echo "ERROR: 指定的 TIEBA_PRIME_KEYSTORE_PATH 不存在: $RESOLVED_KEYSTORE_PATH" >&2
    exit 1
  fi
  if [[ -z "${TIEBA_PRIME_KEYSTORE_PASS:-}" ]]; then
    echo "ERROR: 使用 TIEBA_PRIME_KEYSTORE_PATH 时必须同时设置 TIEBA_PRIME_KEYSTORE_PASS。" >&2
    exit 1
  fi
  if [[ -z "${TIEBA_PRIME_KEY_ALIAS:-}" ]]; then
    echo "ERROR: 使用 TIEBA_PRIME_KEYSTORE_PATH 时必须同时设置 TIEBA_PRIME_KEY_ALIAS。" >&2
    exit 1
  fi
  SIGNING_MODE="release"
else
  if [[ "$BUILD_PROFILE" == "release" && "$ALLOW_DEV_SIGNING" != "1" ]]; then
    echo "ERROR: --release 模式未设置 TIEBA_PRIME_KEYSTORE_PATH；如需本地自签名测试包，请显式传入 --allow-dev-signing 或设置 TIEBA_PRIME_ALLOW_DEV_SIGNING=1。" >&2
    exit 1
  fi
  if [[ -z "$KEYTOOL_BIN" ]]; then
    echo "ERROR: 未设置 TIEBA_PRIME_KEYSTORE_PATH 且未检测到 keytool，无法生成本地开发签名密钥。" >&2
    exit 1
  fi
fi
echo "  [SIGNING] SIGNING_MODE=$SIGNING_MODE"

echo "==> [3/6] 重新构建当前前端产物 apps/web/dist"
if [[ -d "$ROOT_DIR/apps/web/node_modules" ]]; then
  if command -v pnpm >/dev/null 2>&1; then
    (cd "$ROOT_DIR" && pnpm --filter @tieba-prime/web build)
  elif command -v corepack >/dev/null 2>&1; then
    (cd "$ROOT_DIR" && corepack pnpm --filter @tieba-prime/web build)
  else
    ROOT_PNPM_VER="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1])).get("packageManager",""))' "$ROOT_DIR/package.json" 2>/dev/null || true)"
    ROOT_PNPM_VER="${ROOT_PNPM_VER:-pnpm@12.14.0}"
    (cd "$ROOT_DIR" && npx --yes "$ROOT_PNPM_VER" --filter @tieba-prime/web build)
  fi
elif [[ ! -d "$ROOT_DIR/apps/web/dist" ]]; then
  echo "ERROR: 未找到 apps/web/dist，且尚未安装前端依赖，请先安装并构建前端。" >&2
  exit 1
else
  echo "  [WARN] 未检测到 node_modules，复用现有 apps/web/dist（正式发布前请确保已重新构建）" >&2
fi
fi

echo "==> [4/6] 初始化 Tauri Android 工程并同步原生登录/通知插件"
cd "$TAURI_DIR"

if [[ ! -d "$TAURI_DIR/gen/android" ]]; then
  if [[ "$SYNC_ONLY" -eq 1 ]]; then
    echo "ERROR: $TAURI_DIR/gen/android 不存在，--sync-only 无法执行 Tauri init" >&2
    exit 1
  fi
  "${TAURI_CMD[@]}" android init
fi

JAVA_PKG_DIR="$TAURI_DIR/gen/android/app/src/main/java/com/tiebaprime/app"
mkdir -p "$JAVA_PKG_DIR"
shopt -s nullglob
for kt_file in "$PLUGIN_DIR"/*.kt; do
  cp -f "$kt_file" "$JAVA_PKG_DIR/$(basename "$kt_file")"
done
shopt -u nullglob

# 幂等同步亮暗主题（设置 windowBackground 避免冷启动白闪并与安全区融色）
RES_VALUES_DIR="$TAURI_DIR/gen/android/app/src/main/res/values"
RES_VALUES_NIGHT_DIR="$TAURI_DIR/gen/android/app/src/main/res/values-night"
mkdir -p "$RES_VALUES_DIR" "$RES_VALUES_NIGHT_DIR"
if [[ -f "$PLUGIN_DIR/themes.xml" ]]; then
  cp -f "$PLUGIN_DIR/themes.xml" "$RES_VALUES_DIR/themes.xml"
fi
if [[ -f "$PLUGIN_DIR/themes-night.xml" ]]; then
  cp -f "$PLUGIN_DIR/themes-night.xml" "$RES_VALUES_NIGHT_DIR/themes.xml"
fi

# 静态断言：MainActivity 与 TiebaLoginActivity 均须适配 Android 14 WindowInsets 安全区
for act_file in "$JAVA_PKG_DIR/MainActivity.kt" "$JAVA_PKG_DIR/TiebaLoginActivity.kt"; do
  if ! grep -q "setOnApplyWindowInsetsListener" "$act_file"; then
    echo "ERROR: $act_file 缺少 setOnApplyWindowInsetsListener 安全区适配" >&2
    exit 1
  fi
done

# 静态断言 1：MainActivity 须支持运行期动态深浅色同步（onConfigurationChanged / onResume / applySystemBarsTheme / WindowCompat.getInsetsController）
for token in "onConfigurationChanged" "onResume" "applySystemBarsTheme" "WindowCompat.getInsetsController"; do
  if ! grep -q "$token" "$JAVA_PKG_DIR/MainActivity.kt"; then
    echo "ERROR: $JAVA_PKG_DIR/MainActivity.kt 缺少运行期深浅色同步实现: $token" >&2
    exit 1
  fi
done

# 静态断言 2：TiebaLoginActivity 顶栏标题须锁单行防折行
if ! grep -q "maxLines = 1" "$JAVA_PKG_DIR/TiebaLoginActivity.kt"; then
  echo "ERROR: $JAVA_PKG_DIR/TiebaLoginActivity.kt 缺少标题单行约束 (maxLines = 1)" >&2
  exit 1
fi

# 静态断言 3：AndroidManifest.xml 的 MainActivity 须声明 uiMode configChanges
if [[ -f "$TAURI_DIR/gen/android/app/src/main/AndroidManifest.xml" ]]; then
  if ! grep -q "uiMode" "$TAURI_DIR/gen/android/app/src/main/AndroidManifest.xml"; then
    echo "ERROR: AndroidManifest.xml 缺少 uiMode 配置项，运行期深浅色切换无法触发 onConfigurationChanged" >&2
    exit 1
  fi
fi

# 动态同步 versionCode（从 tauri.conf.json 读取，默认 6，幂等写入 tauri.properties）
TAURI_PROPS_FILE="$TAURI_DIR/gen/android/app/tauri.properties"
REQUIRED_VERSION_CODE="$(python3 -c 'import json,sys; d=json.load(open(sys.argv[1])); print(d.get("bundle",{}).get("android",{}).get("versionCode", 6))' "$TAURI_DIR/tauri.conf.json" 2>/dev/null || echo 6)"
if [[ ! "$REQUIRED_VERSION_CODE" =~ ^[0-9]+$ ]]; then
  echo "ERROR: versionCode 必须为纯数字，实际读取到: $REQUIRED_VERSION_CODE" >&2
  exit 1
fi
if [[ -f "$TAURI_PROPS_FILE" ]]; then
  if grep -q "^tauri\.android\.versionCode=" "$TAURI_PROPS_FILE"; then
    sed -i "s/^tauri\.android\.versionCode=.*/tauri.android.versionCode=${REQUIRED_VERSION_CODE}/" "$TAURI_PROPS_FILE"
  else
    printf '\ntauri.android.versionCode=%s\n' "$REQUIRED_VERSION_CODE" >> "$TAURI_PROPS_FILE"
  fi
fi

# 幂等同步方案 1-B 自适应图标与资源（mipmap-anydpi-v26、values/ic_launcher_background.xml、全 DPI 前景与回退）
PLUGIN_RES_DIR="$PLUGIN_DIR/res"
ANDROID_RES_DIR="$TAURI_DIR/gen/android/app/src/main/res"
if [[ -d "$PLUGIN_RES_DIR" ]]; then
  cp -rf "$PLUGIN_RES_DIR/." "$ANDROID_RES_DIR/"
  echo "  [OK] 已同步方案 1-B 自适应图标与资源至 $ANDROID_RES_DIR"
fi
for req_res in "$ANDROID_RES_DIR/values/ic_launcher_background.xml" "$ANDROID_RES_DIR/mipmap-anydpi-v26/ic_launcher.xml" "$ANDROID_RES_DIR/mipmap-anydpi-v26/ic_launcher_round.xml"; do
  if [[ ! -f "$req_res" ]]; then
    echo "ERROR: Android 自适应图标资源缺失: $req_res" >&2
    exit 1
  fi
done
echo "  [OK] 已同步全部 Kotlin 插件与后台保活源文件至 $JAVA_PKG_DIR"

RES_XML_DIR="$TAURI_DIR/gen/android/app/src/main/res/xml"
NET_SEC_SRC="$PLUGIN_DIR/network_security_config.xml"
NET_SEC_DST="$RES_XML_DIR/network_security_config.xml"
if [[ -f "$NET_SEC_SRC" ]]; then
  mkdir -p "$RES_XML_DIR"
  cp -f "$NET_SEC_SRC" "$NET_SEC_DST"
  echo "  [OK] 已同步 network_security_config.xml 至 $NET_SEC_DST"
fi

# 幂等同步 android-plugin/res/**（含 res/xml/data_extraction_rules.xml 等）
PLUGIN_RES_DIR="$PLUGIN_DIR/res"
ANDROID_RES_DIR="$TAURI_DIR/gen/android/app/src/main/res"
if [[ -d "$PLUGIN_RES_DIR" ]]; then
  mkdir -p "$ANDROID_RES_DIR"
  cp -rf "$PLUGIN_RES_DIR/." "$ANDROID_RES_DIR/"
  echo "  [OK] 已同步 android-plugin/res/ 至 $ANDROID_RES_DIR"
fi
if [[ ! -f "$RES_XML_DIR/data_extraction_rules.xml" ]]; then
  echo "ERROR: 缺少 $RES_XML_DIR/data_extraction_rules.xml（Android 12+ 禁备份规则）" >&2
  exit 1
fi

# 幂等同步 proguard-rules.pro（确保新初始化工程启用 R8 后保留桥接插件类）
PROGUARD_SRC="$PLUGIN_DIR/proguard-rules.pro"
PROGUARD_DST="$TAURI_DIR/gen/android/app/proguard-rules.pro"
if [[ -f "$PROGUARD_SRC" ]]; then
  cp -f "$PROGUARD_SRC" "$PROGUARD_DST"
  echo "  [OK] 已同步 proguard-rules.pro 至 $PROGUARD_DST"
fi

# 幂等同步 android-plugin/androidTest/**（单一事实来源，避免 gen/ 被 gitignore 丢失冒烟测试）
PLUGIN_ANDROID_TEST_DIR="$PLUGIN_DIR/androidTest"
ANDROID_TEST_DST_DIR="$TAURI_DIR/gen/android/app/src/androidTest"
if [[ -d "$PLUGIN_ANDROID_TEST_DIR" ]]; then
  mkdir -p "$ANDROID_TEST_DST_DIR"
  cp -rf "$PLUGIN_ANDROID_TEST_DIR/." "$ANDROID_TEST_DST_DIR/"
  echo "  [OK] 已同步 android-plugin/androidTest/ 至 $ANDROID_TEST_DST_DIR"
fi
if [[ ! -f "$ANDROID_TEST_DST_DIR/java/com/tiebaprime/app/TiebaPrimeEmulatorSmokeTest.kt" ]]; then
  echo "ERROR: 缺少 $ANDROID_TEST_DST_DIR/java/com/tiebaprime/app/TiebaPrimeEmulatorSmokeTest.kt" >&2
  exit 1
fi

# 幂等修补 gen/android/app/build.gradle.kts（testInstrumentationRunner、androidTest 依赖、release R8）
APP_GRADLE_FILE="$TAURI_DIR/gen/android/app/build.gradle.kts"
if [[ -f "$APP_GRADLE_FILE" ]]; then
  python3 - "$APP_GRADLE_FILE" <<'PY'
import pathlib
import re
import sys

gradle_path = pathlib.Path(sys.argv[1])
src = gradle_path.read_text(encoding="utf-8")

def find_block_span(text, header_pattern):
    m = re.search(header_pattern, text)
    if not m:
        return None
    open_brace = text.find("{", m.start())
    if open_brace == -1:
        return None
    depth = 0
    for idx in range(open_brace, len(text)):
        ch = text[idx]
        if ch == "{":
            depth += 1
        elif ch == "}":
            depth -= 1
            if depth == 0:
                return (open_brace, idx)
    return None

def replace_block(text, header_pattern, updater, label):
    span = find_block_span(text, header_pattern)
    if span is None:
        raise SystemExit(f"ERROR: 未在 {gradle_path} 中找到 {label} 代码块")
    start, end = span
    body = text[start + 1 : end]
    new_body = updater(body)
    return text[: start + 1] + new_body + text[end:]

def ensure_default_config(body):
    runner_line = 'testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"'
    if "testInstrumentationRunner" in body:
        body = re.sub(
            r'testInstrumentationRunner\s*=\s*"[^"]*"',
            runner_line,
            body,
        )
    else:
        body = body.rstrip() + f"\n        {runner_line}\n    "
    return body

def ensure_release_build_type(body):
    if re.search(r'\bisMinifyEnabled\s*=', body):
        body = re.sub(r'\bisMinifyEnabled\s*=\s*\w+', 'isMinifyEnabled = true', body)
    else:
        body = f"\n            isMinifyEnabled = true" + body
    if "proguardFiles(" not in body:
        proguard_block = (
            '            proguardFiles(\n'
            '                *fileTree(".") {\n'
            '                  include("**/*.pro")\n'
            '                  exclude("build/**")\n'
            '                }.files.toTypedArray()\n'
            '            )\n'
        )
        body = body.rstrip() + "\n" + proguard_block + "        "
    return body

REQUIRED_ANDROID_TEST_DEPS = [
    ("androidx.test:core:", '    androidTestImplementation("androidx.test:core:1.6.1")'),
    ("androidx.test:runner:", '    androidTestImplementation("androidx.test:runner:1.6.2")'),
    ("androidx.test:rules:", '    androidTestImplementation("androidx.test:rules:1.6.1")'),
    ("androidx.test.ext:junit:", '    androidTestImplementation("androidx.test.ext:junit:1.2.1")'),
    ("androidx.test.espresso:espresso-core:", '    androidTestImplementation("androidx.test.espresso:espresso-core:3.6.1")'),
    ("androidx.test.espresso:espresso-web:", '    androidTestImplementation("androidx.test.espresso:espresso-web:3.6.1")'),
    ("androidx.test.uiautomator:uiautomator:", '    androidTestImplementation("androidx.test.uiautomator:uiautomator:2.3.0")'),
]

def ensure_dependencies(body):
    missing = [
        line for key, line in REQUIRED_ANDROID_TEST_DEPS
        if f'androidTestImplementation("{key}' not in body
    ]
    if missing:
        body = body.rstrip() + "\n" + "\n".join(missing) + "\n"
    return body

updated = src
updated = replace_block(updated, r'\bdefaultConfig\s*\{', ensure_default_config, "defaultConfig")
updated = replace_block(updated, r'\bgetByName\("release"\)\s*\{', ensure_release_build_type, 'getByName("release")')
updated = replace_block(updated, r'\bdependencies\s*\{', ensure_dependencies, "dependencies")

if updated != src:
    gradle_path.write_text(updated, encoding="utf-8")
    print(f"  [OK] 已幂等更新 {gradle_path}（testInstrumentationRunner、androidTest 依赖、release R8）")
else:
    print(f"  [OK] {gradle_path} 已对齐 testInstrumentationRunner、androidTest 依赖与 release R8")

# Post-patch assertions
verified = gradle_path.read_text(encoding="utf-8")
if 'testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"' not in verified:
    raise SystemExit(f"ERROR: {gradle_path} 缺少 AndroidJUnitRunner 配置")
rel_span = find_block_span(verified, r'\bgetByName\("release"\)\s*\{')
if rel_span is None:
    raise SystemExit(f"ERROR: {gradle_path} 缺少 release buildType")
rel_body = verified[rel_span[0] + 1 : rel_span[1]]
if "isMinifyEnabled = true" not in rel_body or "proguardFiles(" not in rel_body:
    raise SystemExit(f"ERROR: {gradle_path} release buildType 缺少 isMinifyEnabled = true 或 proguardFiles")
for key, _ in REQUIRED_ANDROID_TEST_DEPS:
    if f'androidTestImplementation("{key}' not in verified:
        raise SystemExit(f"ERROR: {gradle_path} 缺少 androidTestImplementation 依赖: {key}")
PY
fi

MANIFEST_FILE="$TAURI_DIR/gen/android/app/src/main/AndroidManifest.xml"
MANIFEST_SNIPPET="$PLUGIN_DIR/AndroidManifest.snippet.xml"
if [[ -f "$MANIFEST_FILE" && -f "$MANIFEST_SNIPPET" ]]; then
  python3 - "$MANIFEST_FILE" "$MANIFEST_SNIPPET" <<'PY'
import copy
import pathlib
import sys
import xml.etree.ElementTree as ET

ANDROID_NS = "http://schemas.android.com/apk/res/android"
ET.register_namespace("android", ANDROID_NS)

def attr(elem, name):
    return elem.attrib.get(f"{{{ANDROID_NS}}}{name}")

def local_tag(elem):
    return elem.tag.split("}", 1)[-1]

def intent_filter_signature(elem):
    actions = sorted(attr(c, "name") or "" for c in elem if local_tag(c) == "action")
    categories = sorted(attr(c, "name") or "" for c in elem if local_tag(c) == "category")
    data = sorted(
        (
            attr(c, "scheme") or "",
            attr(c, "host") or "",
            attr(c, "pathPrefix") or "",
            attr(c, "path") or "",
            attr(c, "pathPattern") or "",
            attr(c, "pathSuffix") or "",
            attr(c, "mimeType") or "",
        )
        for c in elem
        if local_tag(c) == "data"
    )
    return (tuple(actions), tuple(categories), tuple(data))

manifest_path = pathlib.Path(sys.argv[1])
snippet_path = pathlib.Path(sys.argv[2])

manifest_tree = ET.parse(manifest_path)
manifest_root = manifest_tree.getroot()
if local_tag(manifest_root) != "manifest":
    raise SystemExit("ERROR: AndroidManifest.xml 根节点不是 <manifest>")

snippet_raw = snippet_path.read_text(encoding="utf-8")
snippet_root = ET.fromstring(f'<root xmlns:android="{ANDROID_NS}">{snippet_raw}</root>')

application = next((c for c in manifest_root if local_tag(c) == "application"), None)
if application is None:
    raise SystemExit("ERROR: AndroidManifest.xml 缺少 <application> 节点")

# 0. Idempotently ensure android:networkSecurityConfig="@xml/network_security_config"
net_sec_attr = f"{{{ANDROID_NS}}}networkSecurityConfig"
if application.attrib.get(net_sec_attr) != "@xml/network_security_config":
    application.attrib[net_sec_attr] = "@xml/network_security_config"
application.set(f"{{{ANDROID_NS}}}allowBackup", "false")
application.set(f"{{{ANDROID_NS}}}fullBackupContent", "false")
application.set(f"{{{ANDROID_NS}}}dataExtractionRules", "@xml/data_extraction_rules")

# 1. Idempotently merge <uses-permission> by android:name
existing_perms = {
    attr(c, "name") for c in manifest_root if local_tag(c) == "uses-permission"
}
required_perms = []
for child in snippet_root:
    if local_tag(child) == "uses-permission":
        perm_name = attr(child, "name")
        if perm_name:
            required_perms.append(perm_name)
        if perm_name and perm_name not in existing_perms:
            manifest_root.insert(0, copy.deepcopy(child))
            existing_perms.add(perm_name)

# 1b. Idempotently merge <queries><package .../> and <intent>...</intent></queries> for Android 11+
existing_queries = next((c for c in manifest_root if local_tag(c) == "queries"), None)
required_query_packages = []
required_query_intents = []
for child in snippet_root:
    if local_tag(child) == "queries":
        if existing_queries is None:
            existing_queries = ET.Element("queries")
            manifest_root.insert(0, existing_queries)
        existing_pkgs = {
            attr(p, "name") for p in existing_queries if local_tag(p) == "package"
        }
        existing_intents = {
            intent_filter_signature(i) for i in existing_queries if local_tag(i) == "intent"
        }
        for qchild in child:
            if local_tag(qchild) == "package":
                pkg_name = attr(qchild, "name")
                if pkg_name:
                    required_query_packages.append(pkg_name)
                    if pkg_name not in existing_pkgs:
                        existing_queries.append(copy.deepcopy(qchild))
                        existing_pkgs.add(pkg_name)
            elif local_tag(qchild) == "intent":
                sig = intent_filter_signature(qchild)
                required_query_intents.append(sig)
                if sig not in existing_intents:
                    existing_queries.append(copy.deepcopy(qchild))
                    existing_intents.add(sig)

# 2. Idempotently merge <activity> by android:name (handles both /> and </activity>)
application.set(f"{{{ANDROID_NS}}}enableOnBackInvokedCallback", "false")
existing_activities = {
    attr(c, "name"): c for c in application if local_tag(c) == "activity"
}
required_activities = []
for child in snippet_root:
    if local_tag(child) == "activity":
        act_name = attr(child, "name")
        if act_name:
            required_activities.append(act_name)
        if act_name and act_name not in existing_activities:
            cloned = copy.deepcopy(child)
            application.append(cloned)
            existing_activities[act_name] = cloned
        elif act_name and act_name in existing_activities:
            target_act = existing_activities[act_name]
            for k, v in child.attrib.items():
                target_act.set(k, v)

# 2b. Idempotently merge <service> by android:name (with child <property> and <intent-filter> nodes)
existing_services = {
    attr(c, "name"): c for c in application if local_tag(c) == "service"
}
required_services = []
required_service_props = []
required_service_filters = []
for child in snippet_root:
    if local_tag(child) == "service":
        svc_name = attr(child, "name")
        if svc_name:
            required_services.append(svc_name)
        if svc_name and svc_name not in existing_services:
            cloned = copy.deepcopy(child)
            application.append(cloned)
            existing_services[svc_name] = cloned
        elif svc_name and svc_name in existing_services:
            target_svc = existing_services[svc_name]
            for k, v in child.attrib.items():
                target_svc.set(k, v)
            existing_props = {
                attr(p, "name"): p for p in target_svc if local_tag(p) == "property"
            }
            existing_svc_filters = {
                intent_filter_signature(f) for f in target_svc if local_tag(f) == "intent-filter"
            }
            for item in child:
                if local_tag(item) == "property":
                    prop_name = attr(item, "name")
                    if prop_name and prop_name not in existing_props:
                        target_svc.append(copy.deepcopy(item))
                    elif prop_name:
                        for k, v in item.attrib.items():
                            existing_props[prop_name].set(k, v)
                elif local_tag(item) == "intent-filter":
                    sig = intent_filter_signature(item)
                    if sig not in existing_svc_filters:
                        target_svc.append(copy.deepcopy(item))
                        existing_svc_filters.add(sig)
        for item in child:
            if local_tag(item) == "property" and attr(item, "name"):
                required_service_props.append((svc_name, attr(item, "name"), attr(item, "value")))
            elif local_tag(item) == "intent-filter":
                required_service_filters.append((svc_name, intent_filter_signature(item)))

# 2c. Idempotently merge <receiver> by android:name (with child <intent-filter> nodes)
existing_receivers = {
    attr(c, "name"): c for c in application if local_tag(c) == "receiver"
}
required_receivers = []
required_receiver_filters = []
for child in snippet_root:
    if local_tag(child) == "receiver":
        rcv_name = attr(child, "name")
        if rcv_name:
            required_receivers.append(rcv_name)
        if rcv_name and rcv_name not in existing_receivers:
            cloned = copy.deepcopy(child)
            application.append(cloned)
            existing_receivers[rcv_name] = cloned
        elif rcv_name and rcv_name in existing_receivers:
            target_rcv = existing_receivers[rcv_name]
            for k, v in child.attrib.items():
                target_rcv.set(k, v)
            existing_rcv_filters = {
                intent_filter_signature(f) for f in target_rcv if local_tag(f) == "intent-filter"
            }
            for filt in child:
                if local_tag(filt) == "intent-filter":
                    sig = intent_filter_signature(filt)
                    if sig not in existing_rcv_filters:
                        target_rcv.append(copy.deepcopy(filt))
                        existing_rcv_filters.add(sig)
        for filt in child:
            if local_tag(filt) == "intent-filter":
                required_receiver_filters.append((rcv_name, intent_filter_signature(filt)))

# 3. Idempotently configure MainActivity softInputMode & merge <intent-filter>
main_activity = next(
    (
        c
        for c in application
        if local_tag(c) == "activity"
        and ((attr(c, "name") or "").endswith(".MainActivity") or attr(c, "name") == "MainActivity")
    ),
    None,
)
if main_activity is not None:
    main_activity.set(f"{{{ANDROID_NS}}}windowSoftInputMode", "adjustResize")
    main_activity.set(f"{{{ANDROID_NS}}}launchMode", "singleTask")
required_filters = []
snippet_filters = [c for c in snippet_root if local_tag(c) == "intent-filter"]
if snippet_filters:
    if main_activity is None:
        raise SystemExit("ERROR: AndroidManifest.xml 缺少 MainActivity，无法合并深链 intent-filter")
    # 若 snippet 已包含无 host 限制的 tiebaprime scheme 过滤器，移除旧版冗余的 tiebaprime://open 单 host 过滤器
    has_full_tiebaprime_scheme = any(
        local_tag(d) == "data"
        and attr(d, "scheme") == "tiebaprime"
        and not attr(d, "host")
        for filt in snippet_filters
        for d in filt
    )
    legacy_open_sig = (
        ("android.intent.action.VIEW",),
        ("android.intent.category.BROWSABLE", "android.intent.category.DEFAULT"),
        (("tiebaprime", "open", "", "", "", "", ""),),
    )
    if has_full_tiebaprime_scheme:
        for child in list(main_activity):
            if local_tag(child) == "intent-filter" and intent_filter_signature(child) == legacy_open_sig:
                main_activity.remove(child)

    existing_filters_by_sig = {
        intent_filter_signature(c): c for c in main_activity if local_tag(c) == "intent-filter"
    }
    for filt in snippet_filters:
        sig = intent_filter_signature(filt)
        expected_label = attr(filt, "label")
        required_filters.append((sig, expected_label))
        if sig not in existing_filters_by_sig:
            cloned = copy.deepcopy(filt)
            main_activity.append(cloned)
            existing_filters_by_sig[sig] = cloned
        elif expected_label is not None:
            existing_filters_by_sig[sig].set(f"{{{ANDROID_NS}}}label", expected_label)

# Write back cleanly
ET.indent(manifest_tree, space="    ")
manifest_tree.write(manifest_path, encoding="utf-8", xml_declaration=True)

# 4. Post-merge assertions
verified_root = ET.parse(manifest_path).getroot()
verified_perms = {attr(c, "name") for c in verified_root if local_tag(c) == "uses-permission"}
verified_app = next((c for c in verified_root if local_tag(c) == "application"), None)
verified_acts = {
    attr(c, "name") for c in verified_app if local_tag(c) == "activity"
} if verified_app is not None else set()
verified_services = {
    attr(c, "name"): c for c in verified_app if local_tag(c) == "service"
} if verified_app is not None else {}
verified_receivers = {
    attr(c, "name"): c for c in verified_app if local_tag(c) == "receiver"
} if verified_app is not None else {}
verified_main = next(
    (
        c
        for c in verified_app
        if local_tag(c) == "activity"
        and ((attr(c, "name") or "").endswith(".MainActivity") or attr(c, "name") == "MainActivity")
    ),
    None,
) if verified_app is not None else None
verified_filters_by_sig = (
    {intent_filter_signature(c): c for c in verified_main if local_tag(c) == "intent-filter"}
    if verified_main is not None
    else {}
)

verified_queries = next((c for c in verified_root if local_tag(c) == "queries"), None)
verified_query_pkgs = {
    attr(p, "name") for p in verified_queries if local_tag(p) == "package"
} if verified_queries is not None else set()
verified_query_intents = {
    intent_filter_signature(i) for i in verified_queries if local_tag(i) == "intent"
} if verified_queries is not None else set()
for pkg in required_query_packages:
    if pkg not in verified_query_pkgs:
        raise SystemExit(f"ERROR: 合并后 AndroidManifest.xml <queries> 缺少包: {pkg}")
for sig in required_query_intents:
    if sig not in verified_query_intents:
        raise SystemExit(f"ERROR: 合并后 AndroidManifest.xml <queries> 缺少 intent: {sig}")
for perm in required_perms:
    if perm not in verified_perms:
        raise SystemExit(f"ERROR: 合并后 AndroidManifest.xml 缺少权限: {perm}")
if verified_app is None or attr(verified_app, "networkSecurityConfig") != "@xml/network_security_config":
    raise SystemExit("ERROR: 合并后 <application> 缺少 android:networkSecurityConfig=\"@xml/network_security_config\"")
if attr(verified_app, "allowBackup") != "false":
    raise SystemExit("ERROR: 合并后 <application> 缺少 android:allowBackup=\"false\"")
if attr(verified_app, "fullBackupContent") != "false":
    raise SystemExit("ERROR: 合并后 <application> 缺少 android:fullBackupContent=\"false\"")
if attr(verified_app, "dataExtractionRules") != "@xml/data_extraction_rules":
    raise SystemExit("ERROR: 合并后 <application> 缺少 android:dataExtractionRules=\"@xml/data_extraction_rules\"")
for act in required_activities:
    if act not in verified_acts:
        raise SystemExit(f"ERROR: 合并后 AndroidManifest.xml 缺少 Activity: {act}")
for svc in required_services:
    if svc not in verified_services:
        raise SystemExit(f"ERROR: 合并后 AndroidManifest.xml 缺少 Service: {svc}")
for svc, prop_name, prop_value in required_service_props:
    svc_node = verified_services.get(svc)
    matched = svc_node is not None and any(
        local_tag(p) == "property"
        and attr(p, "name") == prop_name
        and attr(p, "value") == prop_value
        for p in svc_node
    )
    if not matched:
        raise SystemExit(f"ERROR: Service {svc} 缺少属性 {prop_name}={prop_value}")
for svc, sig in required_service_filters:
    svc_node = verified_services.get(svc)
    svc_sigs = {
        intent_filter_signature(f) for f in svc_node if local_tag(f) == "intent-filter"
    } if svc_node is not None else set()
    if sig not in svc_sigs:
        raise SystemExit(f"ERROR: Service {svc} 缺少 intent-filter: {sig}")
for rcv in required_receivers:
    if rcv not in verified_receivers:
        raise SystemExit(f"ERROR: 合并后 AndroidManifest.xml 缺少 Receiver: {rcv}")
for rcv, sig in required_receiver_filters:
    rcv_node = verified_receivers.get(rcv)
    rcv_sigs = {
        intent_filter_signature(f) for f in rcv_node if local_tag(f) == "intent-filter"
    } if rcv_node is not None else set()
    if sig not in rcv_sigs:
        raise SystemExit(f"ERROR: Receiver {rcv} 缺少 intent-filter: {sig}")
if verified_main is None or attr(verified_main, "launchMode") != "singleTask":
    raise SystemExit("ERROR: 合并后 MainActivity 缺少 android:launchMode=\"singleTask\"")
for sig, expected_label in required_filters:
    matched_filt = verified_filters_by_sig.get(sig)
    if matched_filt is None:
        raise SystemExit(f"ERROR: 合并后 MainActivity 缺少深链 intent-filter: {sig}")
    if expected_label is not None and attr(matched_filt, "label") != expected_label:
        raise SystemExit(
            f"ERROR: 合并后 MainActivity intent-filter label 不匹配: 期望 {expected_label}, 实际 {attr(matched_filt, 'label')}"
        )

print(
    f"  [OK] AndroidManifest.xml 已幂等合并并校验通过 "
    f"(权限 {len(required_perms)} 项, Activity {len(required_activities)} 项, "
    f"Service {len(required_services)} 项, Receiver {len(required_receivers)} 项, "
    f"深链 {len(required_filters)} 项)"
)
PY
else
  echo "  [WARN] 未找到 $MANIFEST_FILE 或 $MANIFEST_SNIPPET，跳过 Manifest 自动合并" >&2
fi

BUILD_TASK_KT="$TAURI_DIR/gen/android/buildSrc/src/main/java/com/tiebaprime/app/kotlin/BuildTask.kt"
if [[ -f "$BUILD_TASK_KT" ]]; then
  python3 - "$BUILD_TASK_KT" "$PINNED_TAURI_CLI" <<'PY'
import pathlib, re, sys

kt_path = pathlib.Path(sys.argv[1])
pinned = sys.argv[2]
src = kt_path.read_text(encoding="utf-8")

src_new = re.sub(
    r'val executable = """npm""";',
    'val executable = """npx""";',
    src,
)
args_replacement = f'listOf("--yes", "{pinned}", "android", "android-studio-script")'
src_new, count = re.subn(
    r'listOf\((?:"run",\s*"--",\s*"tauri"|"--yes",\s*"@tauri-apps/cli@[^"]+"),\s*"android",\s*"android-studio-script"\)',
    args_replacement,
    src_new,
)

if pinned not in src_new:
    raise SystemExit(
        f"ERROR: 无法识别 {kt_path} 中的 Tauri CLI 调用模板，拒绝继续打包（预期包含 {pinned}）"
    )

if src_new != src:
    kt_path.write_text(src_new, encoding="utf-8")
    print(f"  [OK] 已幂等更新 BuildTask.kt 使用 npx --yes {pinned}")
else:
    print(f"  [OK] BuildTask.kt 已对齐 {pinned}")
PY
fi

if [[ "$SYNC_ONLY" -eq 1 ]]; then
  echo "✅ Android 原生插件、资源、androidTest、Manifest 与 build.gradle.kts 同步完成！"
  exit 0
fi

echo "==> [5/6] 打包 Android ${ANDROID_ARCH} APK ($BUILD_PROFILE, target=${TAURI_TARGET})"
BUILD_ARGS=(android build --apk --target "$TAURI_TARGET")
if [[ "$BUILD_PROFILE" == "debug" ]]; then
  BUILD_ARGS+=(--debug)
fi
"${TAURI_CMD[@]}" "${BUILD_ARGS[@]}"

APK_VARIANT_DIR="$TAURI_DIR/gen/android/app/build/outputs/apk"
mapfile -t APK_CANDIDATES < <(
  find "$APK_VARIANT_DIR" -path "*/${BUILD_PROFILE}/*" -name '*.apk' -type f | sort
)
if [[ "${#APK_CANDIDATES[@]}" -eq 0 ]]; then
  echo "ERROR: 构建完成但未在 outputs/apk/**/${BUILD_PROFILE}/ 下找到匹配的 ${BUILD_PROFILE} APK 文件。" >&2
  exit 1
fi
if [[ "${#APK_CANDIDATES[@]}" -gt 1 ]]; then
  # 优先选择与目标架构匹配的 APK；若仍不唯一则直接报错拒绝猜选
  mapfile -t PREFERRED < <(
    printf '%s\n' "${APK_CANDIDATES[@]}" | grep -E "$APK_MATCH_RE" || true
  )
  if [[ "${#PREFERRED[@]}" -eq 1 ]]; then
    APK_FOUND="${PREFERRED[0]}"
  else
    echo "ERROR: 找到多个 ${BUILD_PROFILE} APK 候选，无法唯一确定产物：" >&2
    printf '  - %s\n' "${APK_CANDIDATES[@]}" >&2
    exit 1
  fi
else
  APK_FOUND="${APK_CANDIDATES[0]}"
fi

echo "==> [6/6] 对齐、签名并校验 APK ($SIGNING_MODE)"
SIGN_STAGE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/tieba-prime-apk-sign.XXXXXX")"
DEV_KS_TMP=""
cleanup_sign_stage() {
  rm -rf "$SIGN_STAGE_DIR"
  if [[ -n "$DEV_KS_TMP" ]]; then
    rm -f "$DEV_KS_TMP"
  fi
  unset _TP_KS_PASS _TP_KEY_PASS || true
}
trap cleanup_sign_stage EXIT

ALIGNED_APK="$SIGN_STAGE_DIR/aligned.apk"
SIGNED_APK="$SIGN_STAGE_DIR/signed.apk"

if [[ -z "$ZIPALIGN_BIN" ]]; then
  echo "ERROR: 缺少 zipalign，拒绝继续签名未对齐的 APK！" >&2
  exit 1
fi
"$ZIPALIGN_BIN" -f -p 4 "$APK_FOUND" "$ALIGNED_APK"
echo "  [OK] 已完成 zipalign -f -p 4 对齐"

if [[ "$SIGNING_MODE" == "release" ]]; then
  SIGN_KEYSTORE="$RESOLVED_KEYSTORE_PATH"
  SIGN_ALIAS="$TIEBA_PRIME_KEY_ALIAS"
  export _TP_KS_PASS="$TIEBA_PRIME_KEYSTORE_PASS"
  export _TP_KEY_PASS="${TIEBA_PRIME_KEY_PASS:-$TIEBA_PRIME_KEYSTORE_PASS}"
  echo "  [SIGNING] 使用正式发布密钥签名 (signing_mode=release)"
else
  STATE_DIR="${XDG_STATE_HOME:-$HOME/.local/state}/tieba-prime"
  mkdir -p "$STATE_DIR"
  chmod 700 "$STATE_DIR"
  DEV_KEYSTORE="$STATE_DIR/android-dev.keystore"
  SIGN_KEYSTORE="$DEV_KEYSTORE"
  SIGN_ALIAS="tieba-prime-dev"
  export _TP_KS_PASS="tieba-prime-dev-local"
  export _TP_KEY_PASS="tieba-prime-dev-local"

  if [[ -e "$DEV_KEYSTORE" || -L "$DEV_KEYSTORE" ]]; then
    if [[ -L "$DEV_KEYSTORE" || ! -O "$DEV_KEYSTORE" ]]; then
      echo "ERROR: 开发密钥路径不安全（符号链接或非当前用户所有）: $DEV_KEYSTORE" >&2
      exit 1
    fi
  fi

  if [[ ! -f "$DEV_KEYSTORE" ]]; then
    DEV_KS_TMP="$(mktemp "$STATE_DIR/android-dev.XXXXXX.keystore")"
    rm -f "$DEV_KS_TMP"
    (
      umask 077
      "$KEYTOOL_BIN" -genkeypair \
        -v \
        -keystore "$DEV_KS_TMP" \
        -storetype PKCS12 \
        -alias "$SIGN_ALIAS" \
        -keyalg RSA \
        -keysize 2048 \
        -validity 3650 \
        -dname "CN=Tieba Prime Dev, O=Tieba Prime, C=CN" \
        -storepass:env _TP_KS_PASS \
        -keypass:env _TP_KEY_PASS >/dev/null
    )
    chmod 600 "$DEV_KS_TMP"
    mv -f "$DEV_KS_TMP" "$DEV_KEYSTORE"
    echo "  [OK] 已生成持久化本地自签名开发密钥 (0600): $DEV_KEYSTORE"
  else
    chmod 600 "$DEV_KEYSTORE"
    echo "  [OK] 复用持久化本地自签名开发密钥 (0600): $DEV_KEYSTORE"
  fi
  echo "  [SIGNING] dev-self-signed（本地自签名开发包，仅供测试安装；正式上架或分发请设置 TIEBA_PRIME_KEYSTORE_PATH）"
fi

"$APKSIGNER_BIN" sign \
  --ks "$SIGN_KEYSTORE" \
  --ks-key-alias "$SIGN_ALIAS" \
  --ks-pass env:_TP_KS_PASS \
  --key-pass env:_TP_KEY_PASS \
  --v1-signing-enabled true \
  --v2-signing-enabled true \
  --v3-signing-enabled true \
  --out "$SIGNED_APK" \
  "$ALIGNED_APK"

unset _TP_KS_PASS _TP_KEY_PASS

echo "  [INFO] 运行 apksigner verify --verbose 硬校验门禁..."
if ! "$APKSIGNER_BIN" verify --verbose "$SIGNED_APK"; then
  echo "ERROR: APK 签名校验失败，拒绝输出未通过验证的产物！" >&2
  exit 1
fi

mkdir -p "$DIST_DIR"
cp -f "$SIGNED_APK" "$OUT_APK.tmp"
mv -f "$OUT_APK.tmp" "$OUT_APK"
rm -f "$DIST_DIR/SHA256SUMS.txt"
(
  cd "$DIST_DIR"
  sha256sum "$(basename "$OUT_APK")" > SHA256SUMS.txt
)
echo "  [CHECKSUM] $DIST_DIR/SHA256SUMS.txt"

echo "✅ Android APK 打包并签名校验完成 ($BUILD_PROFILE, signing_mode=$SIGNING_MODE): $OUT_APK (来源: $APK_FOUND)"
