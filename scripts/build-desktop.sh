#!/usr/bin/env bash
set -euo pipefail

export PATH="$HOME/.cargo/bin:$HOME/.local/bin:$PATH"

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DESKTOP_DIR="$ROOT_DIR/apps/desktop"
RES_DIR="$DESKTOP_DIR/resources"
BIN_DIR="$RES_DIR/bin"
WEB_DIR="$RES_DIR/web"

TARGET="${1:-}"
if [ -z "$TARGET" ]; then
  case "$(uname -s)" in
    Linux*)  TARGET="linux" ;;
    Darwin*) TARGET="mac" ;;
    MINGW*|MSYS*|CYGWIN*) TARGET="win" ;;
    *)
      echo "ERROR: 无法识别当前系统，请显式传入 win | linux | mac | all"
      exit 1
      ;;
  esac
fi

if [ "$TARGET" = "-h" ] || [ "$TARGET" = "--help" ]; then
  echo "用法: bash scripts/build-desktop.sh [win|linux|mac|all]"
  echo "环境变量:"
  echo "  SKIP_WEB_BUILD=1   跳过 apps/web 构建（复用现有 dist）"
  echo "  SKIP_RUST_BUILD=1  跳过 Rust tieba-prime 编译"
  exit 0
fi

case "$TARGET" in
  win|linux|mac|all) ;;
  *)
    echo "ERROR: 不支持的目标参数 '$TARGET'，可选值: win | linux | mac | all"
    exit 1
    ;;
esac

resolve_pnpm() {
  if command -v pnpm >/dev/null 2>&1; then
    echo "pnpm"
  elif command -v corepack >/dev/null 2>&1; then
    echo "corepack pnpm"
  else
    echo "npx --yes pnpm@12.14.0"
  fi
}

PNPM_CMD="$(resolve_pnpm)"

default_target_arch() {
  case "$(uname -m)" in
    aarch64|arm64) echo "arm64" ;;
    *) echo "x64" ;;
  esac
}

TARGET_ARCH="${TARGET_ARCH:-$(default_target_arch)}"
case "$TARGET_ARCH" in
  x64|x86_64|amd64) TARGET_ARCH="x64" ;;
  arm64|aarch64) TARGET_ARCH="arm64" ;;
  *)
    echo "ERROR: 不支持的 TARGET_ARCH='$TARGET_ARCH'（仅支持 x64 / arm64）" >&2
    exit 1
    ;;
esac

build_web_assets() {
  mkdir -p "$WEB_DIR"
  if [ "${SKIP_WEB_BUILD:-0}" = "1" ]; then
    echo "==> 跳过前端静态资源构建 (SKIP_WEB_BUILD=1)"
    return 0
  fi

  if [ -f "$ROOT_DIR/apps/web/package.json" ] && [ -d "$ROOT_DIR/apps/web/node_modules" ]; then
    echo "==> 构建前端静态产物 (@tieba-prime/web)"
    (cd "$ROOT_DIR" && $PNPM_CMD --filter @tieba-prime/web build)
  else
    echo "==> 提示: 未检测到已安装的 apps/web 依赖，跳过前端构建"
  fi

  if [ -d "$ROOT_DIR/apps/web/dist" ]; then
    rm -rf "$WEB_DIR"
    mkdir -p "$WEB_DIR"
    cp -a "$ROOT_DIR/apps/web/dist/." "$WEB_DIR/"
    echo "==> 已拷贝 apps/web/dist -> apps/desktop/resources/web/"
  fi
}

build_rust_core() {
  local platform="$1"
  mkdir -p "$BIN_DIR"
  rm -f "$BIN_DIR"/tieba-prime-server*
  if [ "${SKIP_RUST_BUILD:-0}" = "1" ]; then
    echo "==> 跳过 Rust 核心构建 (SKIP_RUST_BUILD=1)"
    case "$platform" in
      linux)
        if [ ! -f "$BIN_DIR/tieba-prime" ]; then
          echo "ERROR: SKIP_RUST_BUILD=1 但缺少目标核心二进制: $BIN_DIR/tieba-prime" >&2
          exit 1
        fi
        ;;
      win)
        if [ ! -f "$BIN_DIR/tieba-prime.exe" ]; then
          echo "ERROR: SKIP_RUST_BUILD=1 但缺少目标核心二进制: $BIN_DIR/tieba-prime.exe" >&2
          exit 1
        fi
        ;;
      mac)
        if [ "$(uname -s)" = "Darwin" ] && [ ! -f "$BIN_DIR/tieba-prime" ]; then
          echo "ERROR: SKIP_RUST_BUILD=1 但缺少目标核心二进制: $BIN_DIR/tieba-prime" >&2
          exit 1
        fi
        ;;
    esac
    return 0
  fi

  case "$platform" in
    linux)
      local rust_target="x86_64-unknown-linux-gnu"
      if [ "$TARGET_ARCH" = "arm64" ]; then
        rust_target="aarch64-unknown-linux-gnu"
      fi
      echo "==> 编译 Rust 核心 (Linux/$TARGET_ARCH: $rust_target)"
      (cd "$ROOT_DIR" && cargo build --release -p tieba-prime --target "$rust_target")
      cp "$ROOT_DIR/target/$rust_target/release/tieba-prime" "$BIN_DIR/tieba-prime"
      chmod +x "$BIN_DIR/tieba-prime"
      ;;
    win)
      local rust_target="x86_64-pc-windows-gnu"
      if [ "$(uname -s)" = "Linux" ] && command -v x86_64-w64-mingw32-gcc >/dev/null 2>&1; then
        export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER="x86_64-w64-mingw32-gcc"
      fi
      if command -v x86_64-w64-mingw32-windres >/dev/null 2>&1; then
        export RC_x86_64_pc_windows_gnu="$(command -v x86_64-w64-mingw32-windres)"
        echo "  [WINRES] RC_x86_64_pc_windows_gnu=$RC_x86_64_pc_windows_gnu"
      fi
      if command -v rustup >/dev/null 2>&1; then
        local installed_targets
        installed_targets="$(rustup target list --installed)"
        if ! grep -qx "$rust_target" <<< "$installed_targets"; then
          echo "==> 安装 Rust 交叉编译目标 $rust_target"
          rustup target add "$rust_target"
        fi
      fi
      echo "==> 编译 Rust 核心 (Windows: $rust_target)"
      (cd "$ROOT_DIR" && cargo build --release -p tieba-prime --target "$rust_target")
      local win_bin="$ROOT_DIR/target/$rust_target/release/tieba-prime.exe"
      if [ -f "$win_bin" ] && command -v x86_64-w64-mingw32-objdump >/dev/null 2>&1; then
        echo "==> 静态检查 Windows PE 资源段与 TLS 依赖..."
        local objdump_sections
        objdump_sections="$(x86_64-w64-mingw32-objdump -h "$win_bin")"
        if ! grep -qE '[[:space:]]\.rsrc([[:space:]]|$)' <<< "$objdump_sections"; then
          echo "ERROR: $win_bin 缺少 .rsrc 资源段（请确认 build.rs 与 winresource 已生效）" >&2
          exit 1
        fi
        local objdump_imports
        objdump_imports="$(x86_64-w64-mingw32-objdump -p "$win_bin" 2>/dev/null || true)"
        if grep -qiE 'libssl|libcrypto' <<< "$objdump_imports"; then
          echo "ERROR: $win_bin 错误引入了 libssl/libcrypto 动态依赖，违反纯 Rust TLS 铁律" >&2
          exit 1
        fi
        echo "  [PE-CHECK] .rsrc 资源段已就绪且零 OpenSSL 依赖"
      fi
      cp "$win_bin" "$BIN_DIR/tieba-prime.exe"
      ;;
    mac)
      if [ "$(uname -s)" != "Darwin" ]; then
        echo "==> 警告: 当前主机非 macOS，跳过 macOS 原生核心编译（请在 macOS 主机或 CI 执行）"
        return 0
      fi
      echo "==> 编译 Rust 核心 (macOS 通用架构 universal: x86_64 + arm64)"
      local mac_x64="x86_64-apple-darwin"
      local mac_arm="aarch64-apple-darwin"
      local built_bins=()
      for mac_target in "$mac_arm" "$mac_x64"; do
        local installed_mac_targets=""
        if command -v rustup >/dev/null 2>&1; then
          installed_mac_targets="$(rustup target list --installed)"
          if ! grep -qx "$mac_target" <<< "$installed_mac_targets"; then
            rustup target add "$mac_target" || true
            installed_mac_targets="$(rustup target list --installed)"
          fi
        fi
        if ! command -v rustup >/dev/null 2>&1 || grep -qx "$mac_target" <<< "$installed_mac_targets"; then
          (cd "$ROOT_DIR" && cargo build --release -p tieba-prime --target "$mac_target")
          built_bins+=("$ROOT_DIR/target/$mac_target/release/tieba-prime")
        fi
      done
      if [ "${#built_bins[@]}" -eq 2 ] && command -v lipo >/dev/null 2>&1; then
        lipo -create -output "$BIN_DIR/tieba-prime" "${built_bins[@]}"
        echo "==> 已合成 macOS universal 核心 (arm64 + x86_64)"
      elif [ "${#built_bins[@]}" -ge 1 ]; then
        cp "${built_bins[0]}" "$BIN_DIR/tieba-prime"
        echo "==> 警告: 仅编译出单个 macOS 架构核心 (${built_bins[0]})，请勿将其打入另一架构包" >&2
      else
        echo "ERROR: 未能编译任何 macOS 架构核心" >&2
        exit 1
      fi
      chmod +x "$BIN_DIR/tieba-prime"
      if command -v file >/dev/null 2>&1; then
        file "$BIN_DIR/tieba-prime"
      fi
      ;;
  esac
}

run_win_electron_builder() {
  # 条件代码签名钩子（OV/EV 与 Azure Trusted Signing 双路径）
  if [ -n "${WIN_CSC_LINK:-}" ] && [ -n "${WIN_CSC_KEY_PASSWORD:-}" ]; then
    echo "  [SIGNING] ov-ev (WIN_CSC_LINK detected)"
  elif [ -n "${AZURE_SIGNING_ENDPOINT:-}" ] && [ -n "${AZURE_SIGNING_ACCOUNT:-}" ] && [ -n "${AZURE_SIGNING_CERT_PROFILE:-}" ]; then
    echo "  [SIGNING] azure-trusted-signing ($AZURE_SIGNING_ACCOUNT/$AZURE_SIGNING_CERT_PROFILE)"
  else
    echo "  [SIGNING] unsigned（未配置签名证书环境变量，保持未签名产物）"
  fi
  local eb_arch_flag="--x64"
  local unpacked_dir="win-unpacked"
  if [ "$TARGET_ARCH" = "arm64" ]; then
    eb_arch_flag="--arm64"
    unpacked_dir="win-arm64-unpacked"
  fi
  if [ "$(uname -s)" != "Linux" ]; then
    (cd "$DESKTOP_DIR" && $PNPM_CMD exec electron-builder --win "$eb_arch_flag" --config electron-builder.yml --publish never)
  elif command -v wine >/dev/null 2>&1 || command -v wine64 >/dev/null 2>&1; then
    echo "==> 检测到本机 Wine，构建 Windows ($TARGET_ARCH) 安装包与便携版"
    (cd "$DESKTOP_DIR" && $PNPM_CMD exec electron-builder --win "$eb_arch_flag" --config electron-builder.yml --publish never)
  elif command -v docker >/dev/null 2>&1 && docker info >/dev/null 2>&1; then
    local eb_image="${ELECTRON_BUILDER_WINE_IMAGE:-electronuserland/builder:wine}"
    local host_uid host_gid
    host_uid="$(id -u)"
    host_gid="$(id -g)"
    echo "==> 未检测到本机 Wine，使用 Docker ($eb_image) 构建 Windows ($TARGET_ARCH) 安装包与便携版"
    mkdir -p "$HOME/.cache/electron" "$HOME/.cache/electron-builder"
    docker run --rm \
      -e ELECTRON_CACHE="/root/.cache/electron" \
      -e ELECTRON_BUILDER_CACHE="/root/.cache/electron-builder" \
      -e CSC_IDENTITY_AUTO_DISCOVERY="false" \
      -v "$ROOT_DIR:/project" \
      -v "$HOME/.cache/electron:/root/.cache/electron" \
      -v "$HOME/.cache/electron-builder:/root/.cache/electron-builder" \
      -w /project/apps/desktop \
      "$eb_image" \
      bash -lc "trap 'chown -R ${host_uid}:${host_gid} /project/apps/desktop/release 2>/dev/null || true' EXIT; ./node_modules/.bin/electron-builder --win ${eb_arch_flag} --config electron-builder.yml --publish never"
  else
    echo "==> 警告: 未检测到 Wine 或可用 Docker，降级构建 Windows ($TARGET_ARCH) 免安装压缩包 (--win zip)"
    (cd "$DESKTOP_DIR" && $PNPM_CMD exec electron-builder --win zip "$eb_arch_flag" --config electron-builder.yml --publish never)
  fi

  echo "  [PE-VERIFY] 校验 Windows ($TARGET_ARCH) 产物 7/7 StringFileInfo 元数据..."
  PYTHONUTF8=1 python3 - "$DESKTOP_DIR" "$unpacked_dir" <<'PY'
import pathlib, struct, sys

if hasattr(sys.stdout, "reconfigure"):
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
if hasattr(sys.stderr, "reconfigure"):
    sys.stderr.reconfigure(encoding="utf-8", errors="replace")

desktop_dir = pathlib.Path(sys.argv[1])
unpacked_dir = sys.argv[2]
targets = [
    desktop_dir / "release" / unpacked_dir / "TiebaPrime.exe",
    desktop_dir / "release" / unpacked_dir / "resources" / "bin" / "tieba-prime.exe",
]
required_keys = [
    "CompanyName",
    "FileDescription",
    "FileVersion",
    "InternalName",
    "LegalCopyright",
    "OriginalFilename",
    "ProductName",
]

for exe in targets:
    if not exe.is_file():
        print(f"ERROR: 缺少 Windows 构建产物: {exe}", file=sys.stderr)
        sys.exit(1)
    data = exe.read_bytes()
    sfi = data.rfind("StringFileInfo".encode("utf-16le"))
    if sfi == -1:
        print(f"ERROR: {exe}: 缺少 StringFileInfo 版本资源块", file=sys.stderr)
        sys.exit(1)
    blk = data[sfi:sfi + 2048]
    for k in required_keys:
        needle = (k + "\x00").encode("utf-16le")
        idx = blk.find(needle)
        if idx == -1:
            print(f"ERROR: {exe}: 缺少 PE StringFileInfo 字段 {k}", file=sys.stderr)
            sys.exit(1)
        _, wvlen, _ = struct.unpack_from("<HHH", blk, idx - 6)
        vs = idx + len(needle)
        if (vs - (idx - 6)) % 4:
            vs += 4 - ((vs - (idx - 6)) % 4)
        val = blk[vs:vs + wvlen * 2].decode("utf-16le", "replace").rstrip("\x00")
        if not val:
            print(f"ERROR: {exe}: PE StringFileInfo 字段 {k} 为空", file=sys.stderr)
            sys.exit(1)
        print(f"    [OK] {exe.name} {k}={val!r}")
PY
}

package_platform() {
  local platform="$1"
  if [ "${SKIP_RUST_BUILD:-0}" != "1" ]; then
    rm -rf "$BIN_DIR"
  fi
  mkdir -p "$BIN_DIR"
  build_rust_core "$platform"

  echo "==> 编译桌面外壳 TypeScript (@tieba-prime/desktop)"
  (cd "$ROOT_DIR" && $PNPM_CMD --filter @tieba-prime/desktop build)

  echo "==> 调用 electron-builder 打包 ($platform)"
  case "$platform" in
    linux)
      local linux_eb_arch="--x64"
      if [ "$TARGET_ARCH" = "arm64" ]; then
        linux_eb_arch="--arm64"
      fi
      (cd "$DESKTOP_DIR" && $PNPM_CMD exec electron-builder --linux "$linux_eb_arch" --config electron-builder.yml --publish never)
      ;;
    win)
      run_win_electron_builder
      ;;
    mac)
      if [ "$(uname -s)" != "Darwin" ]; then
        echo "==> 警告: 当前主机非 macOS，跳过 DMG 打包"
        return 0
      fi
      (cd "$DESKTOP_DIR" && $PNPM_CMD exec electron-builder --mac --config electron-builder.yml --publish never)
      ;;
  esac
}

mkdir -p "$RES_DIR" "$BIN_DIR" "$WEB_DIR" "$DESKTOP_DIR/release"
rm -f "$DESKTOP_DIR/release/SHA256SUMS.txt"
build_web_assets

if [ "$TARGET" = "all" ]; then
  for p in linux win mac; do
    package_platform "$p"
  done
else
  package_platform "$TARGET"
fi

# 为所有发布产物生成纯 ASCII SHA256SUMS.txt
(
  cd "$DESKTOP_DIR/release"
  files=()
  for f in *.exe *.zip *.AppImage *.deb *.dmg; do
    if [ -f "$f" ]; then
      files+=("$f")
    fi
  done
  if [ "${#files[@]}" -gt 0 ]; then
    sha256sum "${files[@]}" > SHA256SUMS.txt
    echo "  [CHECKSUM] $DESKTOP_DIR/release/SHA256SUMS.txt (${#files[@]} files)"
  fi
)

echo "==> 打包完成，产物列表："
ls -lh "$DESKTOP_DIR/release/" 2>/dev/null || echo "    （暂无 release 产物）"
