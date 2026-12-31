#!/usr/bin/env bash
set -euo pipefail

export PATH="$HOME/.cargo/bin:$HOME/.local/bin:$PATH"

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT_DIR="$ROOT_DIR/dist/lite"
WEB_DIST="$ROOT_DIR/apps/web/dist"

BUILD_LINUX=0
BUILD_WINDOWS=0

usage() {
  cat <<'EOF'
用法: bash scripts/build-lite.sh [--linux | --windows | --all]
选项:
  --linux     编译 Linux x64 轻享单文件（默认）
  --windows   交叉编译 Windows x64 轻享单文件（需 x86_64-pc-windows-gnu 与 mingw-w64）
  --all       同时编译 Linux 与 Windows（Windows 工具链缺失时跳过）
  -h, --help  显示帮助
环境变量:
  FORCE_WEB_BUILD=1   即使 apps/web/dist 已存在也重新构建前端
EOF
}

if [ "$#" -eq 0 ]; then
  BUILD_LINUX=1
else
  while [ "$#" -gt 0 ]; do
    case "$1" in
      --linux)   BUILD_LINUX=1 ;;
      --windows) BUILD_WINDOWS=1 ;;
      --all)
        BUILD_LINUX=1
        BUILD_WINDOWS=1
        ;;
      -h|--help)
        usage
        exit 0
        ;;
      *)
        echo "ERROR: 未知参数 '$1'" >&2
        usage >&2
        exit 1
        ;;
    esac
    shift
  done
fi

read_version() {
  local ver
  ver="$(sed -n 's/^version = "\([^"]*\)"/\1/p' "$ROOT_DIR/Cargo.toml" | head -n 1)"
  if [ -z "$ver" ]; then
    echo "ERROR: 无法从 Cargo.toml 读取 workspace 版本号" >&2
    exit 1
  fi
  echo "$ver"
}

resolve_pnpm() {
  if command -v pnpm >/dev/null 2>&1; then
    echo "pnpm"
  elif command -v corepack >/dev/null 2>&1; then
    echo "corepack pnpm"
  else
    echo "npx --yes pnpm@12.14.0"
  fi
}

ensure_web_dist() {
  if [ "${FORCE_WEB_BUILD:-0}" != "1" ] && [ -f "$WEB_DIST/index.html" ]; then
    echo "==> 复用已有前端产物: $WEB_DIST"
    return 0
  fi
  local pnpm_cmd
  pnpm_cmd="$(resolve_pnpm)"
  echo "==> 构建前端静态产物 (@tieba-prime/web)"
  (cd "$ROOT_DIR" && $pnpm_cmd --filter @tieba-prime/web build)
  if [ ! -f "$WEB_DIST/index.html" ]; then
    echo "ERROR: 前端构建完成后仍缺少 $WEB_DIST/index.html" >&2
    exit 1
  fi
}

STAGE_DIR=""

cleanup_stage_dir() {
  if [ -n "${STAGE_DIR:-}" ] && [ -d "${STAGE_DIR}" ]; then
    rm -rf "$STAGE_DIR"
  fi
  STAGE_DIR=""
}

trap cleanup_stage_dir EXIT INT TERM

build_linux_lite() {
  local version="$1"
  local archive="$OUT_DIR/TiebaPrime-${version}-Lite-linux-x64.tar.gz"
  local bin_src="$ROOT_DIR/target/release/tieba-prime"
  echo "==> 编译 Linux 轻享单文件 (embed-web)"
  (cd "$ROOT_DIR" && cargo build --release --features embed-web -p tieba-prime --bin tieba-prime)
  STAGE_DIR="$(mktemp -d)"
  cp "$bin_src" "$STAGE_DIR/tieba-prime"
  chmod +x "$STAGE_DIR/tieba-prime"
  local rc=0
  tar -C "$STAGE_DIR" -czf "$archive" tieba-prime || rc=$?
  cleanup_stage_dir
  if [ "$rc" -ne 0 ]; then
    return "$rc"
  fi
  echo "  [OK] $archive"
  ls -lh "$bin_src" "$archive"
}

build_windows_lite() {
  local version="$1"
  local strict="${2:-1}"
  local rust_target="x86_64-pc-windows-gnu"
  local exe_out="$OUT_DIR/TiebaPrime-${version}-Lite-win-x64.exe"

  if [ "$(uname -s)" = "Linux" ] && ! command -v x86_64-w64-mingw32-gcc >/dev/null 2>&1; then
    if [ "$strict" = "1" ]; then
      echo "ERROR: 未找到 x86_64-w64-mingw32-gcc，无法交叉编译 Windows 轻享版" >&2
      exit 1
    fi
    echo "==> 警告: 未找到 x86_64-w64-mingw32-gcc，跳过 Windows 轻享版构建"
    return 0
  fi

  if command -v rustup >/dev/null 2>&1; then
    local installed_targets
    installed_targets="$(rustup target list --installed)"
    if ! grep -qx "$rust_target" <<< "$installed_targets"; then
      if [ "$strict" = "1" ]; then
        echo "ERROR: Rust 目标 $rust_target 未安装，请先执行: rustup target add $rust_target" >&2
        exit 1
      fi
      echo "==> 警告: Rust 目标 $rust_target 未安装，跳过 Windows 轻享版构建"
      return 0
    fi
  fi

  if [ "$(uname -s)" = "Linux" ]; then
    export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER="x86_64-w64-mingw32-gcc"
    if command -v x86_64-w64-mingw32-windres >/dev/null 2>&1; then
      export RC_x86_64_pc_windows_gnu="$(command -v x86_64-w64-mingw32-windres)"
    fi
  fi

  echo "==> 编译 Windows 轻享单文件 ($rust_target, embed-web)"
  (cd "$ROOT_DIR" && cargo build --release --features embed-web -p tieba-prime --bin tieba-prime --target "$rust_target")
  local win_bin="$ROOT_DIR/target/$rust_target/release/tieba-prime.exe"
  if [ -f "$win_bin" ] && command -v x86_64-w64-mingw32-objdump >/dev/null 2>&1; then
    local objdump_sections
    objdump_sections="$(x86_64-w64-mingw32-objdump -h "$win_bin")"
    if ! grep -qE '[[:space:]]\.rsrc([[:space:]]|$)' <<< "$objdump_sections"; then
      echo "ERROR: $win_bin 缺少 .rsrc 资源段" >&2
      exit 1
    fi
    local objdump_imports
    objdump_imports="$(x86_64-w64-mingw32-objdump -p "$win_bin" 2>/dev/null || true)"
    if grep -qiE 'libssl|libcrypto' <<< "$objdump_imports"; then
      echo "ERROR: $win_bin 错误引入了 libssl/libcrypto 动态依赖" >&2
      exit 1
    fi
  fi
  cp "$win_bin" "$exe_out"
  echo "  [OK] $exe_out"
  ls -lh "$exe_out"
}

VERSION="$(read_version)"
mkdir -p "$OUT_DIR"
ensure_web_dist

if [ "$BUILD_LINUX" -eq 1 ]; then
  build_linux_lite "$VERSION"
fi

if [ "$BUILD_WINDOWS" -eq 1 ]; then
  strict_win=1
  if [ "$BUILD_LINUX" -eq 1 ]; then
    strict_win=0
  fi
  build_windows_lite "$VERSION" "$strict_win"
fi

echo "==> 轻享版构建完成 ($OUT_DIR):"
ls -lh "$OUT_DIR"
