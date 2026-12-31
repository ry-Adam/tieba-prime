#!/usr/bin/env bash
set -euo pipefail
export PATH="$HOME/.cargo/bin:$HOME/.local/bin:$PATH"

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

echo "==> [1/6] Rust workspace check & unit tests (L0) & zero-OpenSSL / lock alignment"
export TS_RS_EXPORT_DIR="$ROOT_DIR/apps/web/src/lib/types/generated"
mkdir -p "$TS_RS_EXPORT_DIR"
cargo test --workspace --lib

python3 - <<'PY'
import pathlib, re, sys

# 1. Verify zero banned native TLS / C++ crate dependencies across lockfiles (pure-Rust rustls only).
for lock_name in ("Cargo.lock", "apps/mobile/src-tauri/Cargo.lock"):
    lock_path = pathlib.Path(lock_name)
    if not lock_path.is_file():
        continue
    text = lock_path.read_text(encoding="utf-8")
    bad = re.findall(
        r'(?ms)^\[\[package\]\]\s+name = "(openssl|openssl-sys|native-tls|libwebp-sys|opencv|zbar-sys)"\s+version = "([^"]+)"',
        text,
    )
    if bad:
        print(f"ERROR: Forbidden native dependency found in {lock_name}: {bad}", file=sys.stderr)
        sys.exit(1)
    print(f"    [OK] {lock_name}: zero openssl/openssl-sys")

# 1b. If workspace introduces `image` crate, require default-features = false and ban rayon/avif/exr.
for manifest in [pathlib.Path("Cargo.toml")] + sorted(pathlib.Path("crates").glob("*/Cargo.toml")):
    if not manifest.is_file():
        continue
    mtext = manifest.read_text(encoding="utf-8")
    for m in re.finditer(r'(?m)^image\s*=\s*(\{[^\n]*\}|"[^"]*")', mtext):
        spec = m.group(1)
        if spec.startswith('"') or "default-features = false" not in spec:
            print(f"ERROR: {manifest}: image crate must specify default-features = false", file=sys.stderr)
            sys.exit(1)
        for forbidden_feat in ("rayon", "avif", "exr"):
            if re.search(rf'["\']{forbidden_feat}["\']', spec):
                print(f"ERROR: {manifest}: image crate must not enable feature '{forbidden_feat}'", file=sys.stderr)
                sys.exit(1)

# 2. Verify scripts/build-android.sh PINNED_TAURI_CLI aligns with apps/mobile/src-tauri/Cargo.lock.
mobile_lock = pathlib.Path("apps/mobile/src-tauri/Cargo.lock")
android_script = pathlib.Path("scripts/build-android.sh")
if mobile_lock.is_file() and android_script.is_file():
    m_lock = re.search(r'(?ms)^\[\[package\]\]\s+name = "tauri"\s+version = "([^"]+)"', mobile_lock.read_text(encoding="utf-8"))
    m_pin = re.search(r'^PINNED_TAURI_CLI="@tauri-apps/cli@([^"]+)"', android_script.read_text(encoding="utf-8"), re.M)
    if not m_lock or not m_pin:
        print("ERROR: Could not parse tauri version from Cargo.lock or PINNED_TAURI_CLI from scripts/build-android.sh", file=sys.stderr)
        sys.exit(1)
    if m_lock.group(1) != m_pin.group(1):
        print(f"ERROR: PINNED_TAURI_CLI ({m_pin.group(1)}) != apps/mobile/src-tauri/Cargo.lock tauri ({m_lock.group(1)})", file=sys.stderr)
        sys.exit(1)
    print(f"    [OK] PINNED_TAURI_CLI aligned with Cargo.lock: @tauri-apps/cli@{m_pin.group(1)}")

# 3. Verify electron-builder.yml uses pure ASCII package internals (productName, deb.packageName, win.executableName).
eb_path = pathlib.Path("apps/desktop/electron-builder.yml")
if eb_path.is_file():
    eb_text = eb_path.read_text(encoding="utf-8")
    checks = [
        ("productName", re.search(r'(?m)^productName:\s*([^\r\n]+)$', eb_text)),
        ("deb.packageName", re.search(r'(?m)^deb:\s*\n(?:[ \t]+[^\r\n]+\n)*?[ \t]+packageName:\s*([^\r\n]+)$', eb_text)),
        ("win.executableName", re.search(r'(?m)^win:\s*\n(?:[ \t]+[^\r\n]+\n)*?[ \t]+executableName:\s*([^\r\n]+)$', eb_text)),
    ]
    for label, match in checks:
        if not match:
            print(f"ERROR: Missing required key {label} in {eb_path}", file=sys.stderr)
            sys.exit(1)
        val = match.group(1).strip().strip('"').strip("'")
        if not val or not all(0x20 <= ord(ch) <= 0x7E for ch in val):
            print(f"ERROR: {label} in {eb_path} must be pure ASCII, got: {val!r}", file=sys.stderr)
            sys.exit(1)
        print(f"    [OK] electron-builder.yml {label}: {val}")
PY

echo "==> [2/5] Verify UI copy contains zero forbidden technical/reference jargon"
if [ -d "apps/web/src" ]; then
  FORBIDDEN_PATTERN='SillyTavern|TauriTavern|Prompt Manager|Lorebook|World Info|WebContentsView|Confirm Token|C0/C1/C2|Token 桶|\bSidecar\b'
  if grep -rnE --include='*.svelte' "$FORBIDDEN_PATTERN" apps/web/src/ ; then
    echo "ERROR: Forbidden technical or reference jargon leaked into UI (.svelte files)!"
    exit 1
  fi

  # Round 7: 故障态底层黑话与启动自救页检查（仅扫描用户可见 UI 文件）
  FAULT_JARGON_PATTERN='ENOENT|EACCES|EADDRINUSE'
  if grep -rnE --include='*.svelte' "$FAULT_JARGON_PATTERN" apps/web/src/ ; then
    echo "ERROR: Forbidden OS fault jargon leaked into UI (.svelte files)!"
    exit 1
  fi
  if [ -f "$ROOT_DIR/apps/desktop/src/main/startup-splash.ts" ]; then
    if grep -nE "$FORBIDDEN_PATTERN|$FAULT_JARGON_PATTERN" "$ROOT_DIR/apps/desktop/src/main/startup-splash.ts"; then
      echo "ERROR: Forbidden jargon leaked into desktop startup splash!"
      exit 1
    fi
  fi

  echo "==> [2.5/6] Verify desktop shell safety & Android/Windows static invariants"
  if [ -d "$ROOT_DIR/apps/desktop/src" ]; then
    if grep -rnE 'shell\s*:\s*true|cmd\.exe|powershell\.exe' "$ROOT_DIR/apps/desktop/src"; then
      echo "ERROR: Forbidden shell execution pattern detected in apps/desktop/src!"
      exit 1
    fi
  fi
  if [ -f "$ROOT_DIR/crates/server/build.rs" ]; then
    if ! grep -q "winresource" "$ROOT_DIR/crates/server/build.rs" || ! grep -q "asInvoker" "$ROOT_DIR/crates/server/build.rs"; then
      echo "ERROR: crates/server/build.rs must configure winresource and asInvoker manifest!"
      exit 1
    fi
  fi
  for act in "$ROOT_DIR/apps/mobile/android-plugin/MainActivity.kt" "$ROOT_DIR/apps/mobile/android-plugin/TiebaLoginActivity.kt"; do
    if [ -f "$act" ] && ! grep -q "setOnApplyWindowInsetsListener" "$act"; then
      echo "ERROR: $act is missing setOnApplyWindowInsetsListener!"
      exit 1
    fi
  done

  echo "==> [3/5] Verify zero native alert/confirm/prompt in frontend"
  if grep -rnE --include='*.svelte' --include='*.ts' '(window\.)?\b(alert|confirm|prompt)\s*\(' apps/web/src/ ; then
    echo "ERROR: Native alert/confirm/prompt detected in frontend!"
    exit 1
  fi

  echo "==> [3.5/6] Verify zero undefined Tailwind v4 tokens/classes in apps/web/src"
  BAD_TOKEN_PATTERN='bg-surface\b|bg-surface-2|bg-panel-2|border-warning|bg-warning|btn-secondary|text-amber-|text-\[var\(--read-'
  if grep -rnE --include='*.svelte' --include='*.ts' --include='*.css' "$BAD_TOKEN_PATTERN" apps/web/src/ ; then
    echo "ERROR: Undefined Tailwind v4 token or class detected in apps/web/src!"
    exit 1
  fi
fi

echo "==> [4/5] Frontend lint, typecheck & build (if installed)"
if [ -d "apps/web/node_modules" ]; then
  npm --prefix apps/web run lint
  npm --prefix apps/web run check
  npm --prefix apps/web run build
  if compgen -G "apps/web/dist/assets/*.css" > /dev/null; then
    if grep -nF 'color:var(--read-' apps/web/dist/assets/*.css ; then
      echo "ERROR: Compiled CSS contains broken color:var(--read- token!"
      exit 1
    fi
  fi
  python3 - <<'PY'
import pathlib
import re

dist_dir = pathlib.Path("apps/web/dist")
index_html = dist_dir / "index.html"
entry_js = None
if index_html.is_file():
    html = index_html.read_text(encoding="utf-8", errors="ignore")
    m = re.search(r'<script[^>]+type="module"[^>]+src="([^"]+\.js)"', html)
    if m:
        candidate = dist_dir / m.group(1).lstrip("./").lstrip("/")
        if candidate.is_file():
            entry_js = candidate
if entry_js is None:
    assets_dir = dist_dir / "assets"
    if assets_dir.is_dir():
        js_files = sorted(assets_dir.glob("*.js"), key=lambda p: p.stat().st_size, reverse=True)
        if js_files:
            entry_js = js_files[0]

if entry_js is not None:
    import gzip
    raw_bytes = entry_js.read_bytes()
    size_bytes = len(raw_bytes)
    kb = size_bytes / 1000.0
    kib = size_bytes / 1024.0
    gz_kb = len(gzip.compress(raw_bytes)) / 1000.0
    print(f"    Entry JS bundle: {entry_js.relative_to(dist_dir)} ({size_bytes} B / {kb:.2f} kB / {kib:.2f} KiB, gzip {gz_kb:.2f} kB)")
    if size_bytes > 390_000:
        raise SystemExit(f"ERROR: Main entry JS chunk exceeds 390,000 B budget ({size_bytes} B)")
PY
else
  echo "    (apps/web/node_modules not installed yet, skipping web check)"
fi

echo "==> [5/6] E2E TypeScript typecheck (if installed)"
if [ -x "$ROOT_DIR/apps/desktop/node_modules/.bin/tsc" ] && [ -f "$ROOT_DIR/tests/e2e/tsconfig.json" ]; then
  "$ROOT_DIR/apps/desktop/node_modules/.bin/tsc" --noEmit -p "$ROOT_DIR/tests/e2e/tsconfig.json"
  echo "    [OK] tests/e2e tsc --noEmit passed"
else
  echo "    (desktop tsc or tests/e2e/tsconfig.json not found, skipping e2e typecheck)"
fi

echo "==> [6/6] Check no secrets accidentally tracked or untracked (redacted output)"
python3 - <<'PY'
import re
import subprocess
import sys

RULES = [
    ("SEC-01", re.compile(r"BDUSS=([A-Za-z0-9_-]{30,})")),
    ("SEC-02", re.compile(r"STOKEN=([A-Za-z0-9_-]{30,})")),
    ("SEC-03", re.compile(r"\b(sk-(?:proj-|ant-)?[A-Za-z0-9_-]{24,})")),
    ("SEC-04", re.compile(r"\b(AIza[0-9A-Za-z_-]{35})\b")),
]
SAFE_MARKERS = ("example", "fixture", "dummy", "fake", "placeholder", "sentinel", "demo_", "test_", "xxxx", "redacted")
SKIP_EXTS = (".png", ".jpg", ".jpeg", ".gif", ".webp", ".ico", ".woff", ".woff2", ".ttf", ".lock", ".pdf", ".zip", ".apk", ".exe")

try:
    proc = subprocess.run(
        ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard"],
        check=True,
        capture_output=True,
    )
except subprocess.CalledProcessError as exc:
    print(f"ERROR: failed to enumerate repository files (exit {exc.returncode})", file=sys.stderr)
    sys.exit(2)

findings = []
for raw_path in proc.stdout.split(b"\0"):
    if not raw_path:
        continue
    path = raw_path.decode("utf-8", errors="replace")
    lower_path = path.lower()
    if lower_path.endswith(SKIP_EXTS) or "target/" in path or "node_modules/" in path:
        continue
    try:
        with open(path, "rb") as fh:
            data = fh.read(2 * 1024 * 1024)
    except OSError:
        continue
    if b"\0" in data[:4096]:
        continue
    text = data.decode("utf-8", errors="ignore")
    for rule_id, pattern in RULES:
        for m in pattern.finditer(text):
            val = m.group(1).lower()
            if any(marker in val for marker in SAFE_MARKERS):
                continue
            findings.append((path, rule_id))
            break

if findings:
    print("ERROR: Potential secret detected (values redacted):", file=sys.stderr)
    for path, rule_id in sorted(set(findings)):
        print(f"  - {path} [{rule_id}]", file=sys.stderr)
    sys.exit(1)
PY

echo "[gate] Delegating HTTP route contract, docs, ts-rs & capability checks to scripts/ci-check-api-compat.sh (SSOT)..."
bash "$ROOT_DIR/scripts/ci-check-api-compat.sh"

echo "✅ Quality gate passed!"
