#!/usr/bin/env bash
set -euo pipefail

export PATH="$HOME/.cargo/bin:$HOME/.local/bin:$PATH"

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT_DIR="coverage-out"
RUN_RUST=0
RUN_WEB=0
RUN_DESKTOP=0
EXPLICIT_LAYER=0
ENFORCE_THRESHOLDS=0
SUMMARY_ONLY=0

# Non-regression floor thresholds (%).
# - Web/Desktop floors are calibrated ~4-5 pts below real local Node V8 baselines
#   measured on 2026-12-31:
#     web (6 exercised src/lib TS modules):      lines 89.42%, funcs 74.71%, branches 82.79%
#     desktop (28 JS modules, incl. preload):    lines 72.78%, funcs 68.49%, branches 72.39%
# - Rust was NOT locally measurable (cargo-llvm-cov / llvm-tools-preview absent on host).
#   Its default floors (35.0 / 30.0 / 0.0) are conservative non-regression thresholds for
#   ~750 Rust tests and 13 offline integration suites; recalibrate to baseline - 3% after the
#   first measured cargo-llvm-cov CI artifact run.
#   Branch floor 0.0 skips branch gating when stable Rust llvm-cov emits branches.count == 0.
RUST_MIN_LINES="${RUST_MIN_LINES:-35.0}"
RUST_MIN_FUNCS="${RUST_MIN_FUNCS:-30.0}"
RUST_MIN_BRANCHES="${RUST_MIN_BRANCHES:-0.0}"

WEB_MIN_LINES="${WEB_MIN_LINES:-85.0}"
WEB_MIN_FUNCS="${WEB_MIN_FUNCS:-70.0}"
WEB_MIN_BRANCHES="${WEB_MIN_BRANCHES:-78.0}"

DESKTOP_MIN_LINES="${DESKTOP_MIN_LINES:-68.0}"
DESKTOP_MIN_FUNCS="${DESKTOP_MIN_FUNCS:-64.0}"
DESKTOP_MIN_BRANCHES="${DESKTOP_MIN_BRANCHES:-68.0}"

usage() {
  cat <<'EOF'
Usage: bash scripts/ci-coverage.sh [options]

Options:
  --rust                 Measure Rust workspace coverage via cargo-llvm-cov
  --web                  Measure apps/web coverage via Node V8 test coverage
  --desktop              Measure apps/desktop coverage via Node V8 test coverage
  --all                  Measure all three layers (default when no layer flag is given)
  --out-dir <dir>        Output directory for LCOV/JSON/Markdown reports (default: coverage-out)
  --enforce-thresholds   Fail if any measured layer falls below its minimum floor
  --summary-only         Aggregate existing *-summary.json reports in --out-dir without running tests
  -h, --help             Show help

Environment overrides:
  RUST_MIN_LINES, RUST_MIN_FUNCS, RUST_MIN_BRANCHES
  WEB_MIN_LINES, WEB_MIN_FUNCS, WEB_MIN_BRANCHES
  DESKTOP_MIN_LINES, DESKTOP_MIN_FUNCS, DESKTOP_MIN_BRANCHES
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --rust)
      RUN_RUST=1
      EXPLICIT_LAYER=1
      shift
      ;;
    --web)
      RUN_WEB=1
      EXPLICIT_LAYER=1
      shift
      ;;
    --desktop)
      RUN_DESKTOP=1
      EXPLICIT_LAYER=1
      shift
      ;;
    --all)
      RUN_RUST=1
      RUN_WEB=1
      RUN_DESKTOP=1
      EXPLICIT_LAYER=1
      shift
      ;;
    --out-dir)
      [[ -n "${2:-}" ]] || { echo "ERROR: --out-dir requires a value" >&2; exit 1; }
      OUT_DIR="$2"
      shift 2
      ;;
    --enforce-thresholds)
      ENFORCE_THRESHOLDS=1
      shift
      ;;
    --summary-only)
      SUMMARY_ONLY=1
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

if [[ "$EXPLICIT_LAYER" -eq 0 ]]; then
  RUN_RUST=1
  RUN_WEB=1
  RUN_DESKTOP=1
fi

mkdir -p "$OUT_DIR"
OUT_DIR="$(cd "$OUT_DIR" && pwd)"

if ! command -v python3 >/dev/null 2>&1; then
  echo "ERROR: python3 is required to parse coverage reports and render summaries." >&2
  exit 1
fi

OVERALL_RC=0

write_error_summary() {
  local layer="$1"
  local tool="$2"
  local status="$3"
  local detail="$4"
  local out_json="$5"

  python3 - "$layer" "$tool" "$status" "$detail" "$out_json" <<'PY'
import json, pathlib, sys
layer, tool, status, detail, out_json = sys.argv[1:6]
payload = {
    "layer": layer,
    "tool": tool,
    "status": status,
    "detail": detail,
    "files": 0,
    "lines": {"covered": 0, "total": 0, "percent": 0.0},
    "functions": {"covered": 0, "total": 0, "percent": 0.0},
    "branches": {"covered": 0, "total": 0, "percent": 0.0},
}
pathlib.Path(out_json).write_text(json.dumps(payload, indent=2) + "\n", encoding="utf-8")
PY
}

lcov_to_summary_json() {
  local layer="$1"
  local tool="$2"
  local scope="$3"
  local lcov_path="$4"
  local json_path="$5"
  local test_rc="$6"

  python3 - "$layer" "$tool" "$scope" "$lcov_path" "$json_path" "$test_rc" <<'PY'
import json, pathlib, sys

layer, tool, scope, lcov_path, json_path, test_rc_str = sys.argv[1:7]
test_rc = int(test_rc_str)
p = pathlib.Path(lcov_path)

files = 0
lf = lh = fnf = fnh = brf = brh = 0

if p.is_file() and p.stat().st_size > 0:
    for raw in p.read_text(encoding="utf-8", errors="replace").splitlines():
        line = raw.strip()
        if line.startswith("SF:"):
            files += 1
        elif line.startswith("LF:"):
            lf += int(line[3:])
        elif line.startswith("LH:"):
            lh += int(line[3:])
        elif line.startswith("FNF:"):
            fnf += int(line[4:])
        elif line.startswith("FNH:"):
            fnh += int(line[4:])
        elif line.startswith("BRF:"):
            brf += int(line[4:])
        elif line.startswith("BRH:"):
            brh += int(line[4:])

def pct(covered, total):
    return round((covered / total) * 100.0, 2) if total > 0 else 0.0

if lf == 0:
    status = "ERROR"
    detail = f"Empty or invalid LCOV report (test exit={test_rc})"
elif test_rc != 0:
    status = "TEST_FAIL"
    detail = f"Test command exited with status {test_rc}"
else:
    status = "PASS"
    detail = ""

payload = {
    "layer": layer,
    "tool": tool,
    "scope": scope,
    "status": status,
    "detail": detail,
    "test_exit_code": test_rc,
    "files": files,
    "lines": {"covered": lh, "total": lf, "percent": pct(lh, lf)},
    "functions": {"covered": fnh, "total": fnf, "percent": pct(fnh, fnf)},
    "branches": {"covered": brh, "total": brf, "percent": pct(brh, brf)},
}
pathlib.Path(json_path).write_text(json.dumps(payload, indent=2) + "\n", encoding="utf-8")
PY
}

check_node_version() {
  if ! command -v node >/dev/null 2>&1; then
    echo "ERROR: node is not installed (Node >= 22.8 is required for native coverage flags)." >&2
    return 1
  fi
  local ver major minor
  ver="$(node -v | sed 's/^v//')"
  major="${ver%%.*}"
  minor="${ver#*.}"
  minor="${minor%%.*}"
  if [[ "$major" -lt 22 || ( "$major" -eq 22 && "$minor" -lt 8 ) ]]; then
    echo "ERROR: Node v${ver} is too old; Node >= 22.8 is required for --test-coverage-include/--test-coverage-exclude." >&2
    return 1
  fi
  return 0
}

run_rust_coverage() {
  local lcov_out="$OUT_DIR/rust.lcov"
  local json_out="$OUT_DIR/rust-summary.json"
  echo "==> [coverage:rust] Measuring Rust workspace coverage via cargo-llvm-cov"

  if ! command -v cargo >/dev/null 2>&1; then
    echo "ERROR: cargo not found on PATH." >&2
    write_error_summary "rust" "cargo-llvm-cov" "MISSING_TOOL" "cargo not found on PATH" "$json_out"
    return 1
  fi

  if ! cargo llvm-cov --version >/dev/null 2>&1; then
    cat >&2 <<'EOF'
ERROR: cargo-llvm-cov is not installed.
Install locally with:
  rustup component add llvm-tools-preview
  cargo install cargo-llvm-cov --locked
In GitHub Actions use:
  dtolnay/rust-toolchain@stable (components: llvm-tools-preview)
  taiki-e/install-action@cargo-llvm-cov
EOF
    write_error_summary "rust" "cargo-llvm-cov" "MISSING_TOOL" "cargo-llvm-cov not installed" "$json_out"
    return 1
  fi

  local has_llvm_tools=0
  if [[ -n "${LLVM_COV:-}" && -n "${LLVM_PROFDATA:-}" ]]; then
    has_llvm_tools=1
  elif command -v rustup >/dev/null 2>&1 && rustup component list --installed 2>/dev/null | grep -qE '^llvm-tools'; then
    has_llvm_tools=1
  elif command -v llvm-cov >/dev/null 2>&1 && command -v llvm-profdata >/dev/null 2>&1; then
    has_llvm_tools=1
  fi

  if [[ "$has_llvm_tools" -eq 0 ]]; then
    cat >&2 <<'EOF'
ERROR: llvm-tools-preview component (llvm-cov / llvm-profdata) is not installed.
Install locally with:
  rustup component add llvm-tools-preview
EOF
    write_error_summary "rust" "cargo-llvm-cov" "MISSING_TOOL" "llvm-tools-preview not installed" "$json_out"
    return 1
  fi

  rm -f "$lcov_out" "$json_out"
  local test_rc=0
  (
    cd "$ROOT_DIR"
    cargo llvm-cov clean --workspace
    cargo llvm-cov --workspace --all-targets --no-report
  ) || test_rc=$?

  local report_rc=0
  (
    cd "$ROOT_DIR"
    cargo llvm-cov report --lcov --output-path "$lcov_out"
    cargo llvm-cov report --json --summary-only --output-path "$json_out"
  ) || report_rc=$?

  if [[ "$report_rc" -ne 0 || ! -s "$json_out" ]]; then
    echo "ERROR: cargo-llvm-cov failed to generate summary report (test_rc=${test_rc}, report_rc=${report_rc})." >&2
    write_error_summary "rust" "cargo-llvm-cov" "ERROR" "Report generation failed (test_rc=${test_rc}, report_rc=${report_rc})" "$json_out"
    return 1
  fi

  if [[ "$test_rc" -ne 0 ]]; then
    echo "ERROR: Rust workspace tests failed under cargo-llvm-cov (exit=${test_rc})." >&2
    return "$test_rc"
  fi
  echo "  [OK] Wrote $lcov_out and $json_out"
  return 0
}

run_web_coverage() {
  local lcov_out="$OUT_DIR/web.lcov"
  local json_out="$OUT_DIR/web-summary.json"
  echo "==> [coverage:web] Measuring apps/web unit test coverage via Node V8 coverage"

  if ! check_node_version; then
    write_error_summary "web" "node-v8" "MISSING_TOOL" "Node >= 22.8 required" "$json_out"
    return 1
  fi

  if [[ ! -d "$ROOT_DIR/apps/web/node_modules" ]]; then
    echo "ERROR: apps/web/node_modules is missing. Run 'pnpm install --frozen-lockfile' first." >&2
    write_error_summary "web" "node-v8" "MISSING_TOOL" "apps/web/node_modules missing" "$json_out"
    return 1
  fi

  rm -f "$lcov_out" "$json_out"
  local test_rc=0
  (
    cd "$ROOT_DIR/apps/web"
    node --test --experimental-test-coverage \
      --test-coverage-include='src/lib/**' \
      --test-coverage-exclude='src/tests/**' \
      --test-reporter=spec --test-reporter-destination=stdout \
      --test-reporter=lcov --test-reporter-destination="$lcov_out" \
      src/tests/*.test.mjs
  ) || test_rc=$?

  lcov_to_summary_json \
    "web" \
    "node --experimental-test-coverage (v8)" \
    "apps/web/src/lib/** (directly imported TS/JS modules)" \
    "$lcov_out" \
    "$json_out" \
    "$test_rc"

  if [[ "$test_rc" -ne 0 ]]; then
    echo "ERROR: apps/web unit tests failed (exit=${test_rc})." >&2
    return "$test_rc"
  fi
  echo "  [OK] Wrote $lcov_out and $json_out"
  return 0
}

run_desktop_coverage() {
  local lcov_out="$OUT_DIR/desktop.lcov"
  local json_out="$OUT_DIR/desktop-summary.json"
  echo "==> [coverage:desktop] Building and measuring apps/desktop coverage via Node V8 coverage"

  if ! check_node_version; then
    write_error_summary "desktop" "node-v8" "MISSING_TOOL" "Node >= 22.8 required" "$json_out"
    return 1
  fi

  local tsc_bin="$ROOT_DIR/apps/desktop/node_modules/.bin/tsc"
  if [[ ! -x "$tsc_bin" ]]; then
    echo "ERROR: $tsc_bin is missing. Run 'pnpm install --frozen-lockfile' first." >&2
    write_error_summary "desktop" "node-v8" "MISSING_TOOL" "apps/desktop/node_modules/.bin/tsc missing" "$json_out"
    return 1
  fi

  rm -f "$lcov_out" "$json_out"
  local build_rc=0
  (
    cd "$ROOT_DIR/apps/desktop"
    "$tsc_bin" -p tsconfig.json
    "$tsc_bin" -p tsconfig.test.json
  ) || build_rc=$?

  if [[ "$build_rc" -ne 0 ]]; then
    echo "ERROR: apps/desktop TypeScript build failed (exit=${build_rc})." >&2
    write_error_summary "desktop" "node-v8" "BUILD_FAIL" "tsc build failed (exit=${build_rc})" "$json_out"
    return "$build_rc"
  fi

  local test_rc=0
  (
    cd "$ROOT_DIR/apps/desktop"
    node --test --experimental-test-coverage \
      --test-coverage-exclude='dist-test/tests/**' \
      --test-coverage-exclude='**/*.test.js' \
      --test-reporter=spec --test-reporter-destination=stdout \
      --test-reporter=lcov --test-reporter-destination="$lcov_out" \
      dist-test/tests/*.test.js dist-test/src/main/*.test.js
  ) || test_rc=$?

  lcov_to_summary_json \
    "desktop" \
    "node --experimental-test-coverage (v8)" \
    "apps/desktop/dist-test/src/** + dist/preload/index.js" \
    "$lcov_out" \
    "$json_out" \
    "$test_rc"

  if [[ "$test_rc" -ne 0 ]]; then
    echo "ERROR: apps/desktop tests failed (exit=${test_rc}). Coverage report preserved at $lcov_out." >&2
    return "$test_rc"
  fi
  echo "  [OK] Wrote $lcov_out and $json_out"
  return 0
}

if [[ "$SUMMARY_ONLY" -eq 0 ]]; then
  if [[ "$RUN_RUST" -eq 1 ]]; then
    if ! run_rust_coverage; then
      OVERALL_RC=1
    fi
  fi
  if [[ "$RUN_WEB" -eq 1 ]]; then
    if ! run_web_coverage; then
      OVERALL_RC=1
    fi
  fi
  if [[ "$RUN_DESKTOP" -eq 1 ]]; then
    if ! run_desktop_coverage; then
      OVERALL_RC=1
    fi
  fi
fi

SUMMARY_MD="$OUT_DIR/coverage-summary.md"
REPORT_RC=0
python3 - \
  "$OUT_DIR" "$SUMMARY_MD" "$ENFORCE_THRESHOLDS" \
  "$RUN_RUST" "$RUN_WEB" "$RUN_DESKTOP" "$SUMMARY_ONLY" \
  "$RUST_MIN_LINES" "$RUST_MIN_FUNCS" "$RUST_MIN_BRANCHES" \
  "$WEB_MIN_LINES" "$WEB_MIN_FUNCS" "$WEB_MIN_BRANCHES" \
  "$DESKTOP_MIN_LINES" "$DESKTOP_MIN_FUNCS" "$DESKTOP_MIN_BRANCHES" <<'PY' || REPORT_RC=$?
import json, pathlib, sys

out_dir = pathlib.Path(sys.argv[1])
summary_md = pathlib.Path(sys.argv[2])
enforce = sys.argv[3] == "1"
run_flags = {
    "rust": sys.argv[4] == "1",
    "web": sys.argv[5] == "1",
    "desktop": sys.argv[6] == "1",
}
summary_only = sys.argv[7] == "1"
thresholds = {
    "rust": {
        "lines": float(sys.argv[8]),
        "functions": float(sys.argv[9]),
        "branches": float(sys.argv[10]),
    },
    "web": {
        "lines": float(sys.argv[11]),
        "functions": float(sys.argv[12]),
        "branches": float(sys.argv[13]),
    },
    "desktop": {
        "lines": float(sys.argv[14]),
        "functions": float(sys.argv[15]),
        "branches": float(sys.argv[16]),
    },
}

labels = {
    "rust": "Rust (`crates/*`)",
    "web": "Web (`apps/web`)",
    "desktop": "Desktop (`apps/desktop`)",
}

def load_layer(name):
    path = out_dir / f"{name}-summary.json"
    if not path.is_file():
        return None
    data = json.loads(path.read_text(encoding="utf-8"))
    # Raw cargo-llvm-cov --json --summary-only format
    if "data" in data and isinstance(data["data"], list) and data["data"]:
        entry = data["data"][0]
        totals = entry.get("totals", {})
        files_count = len(entry.get("files", []))
        def norm(metric):
            m = totals.get(metric) or {}
            total = int(m.get("count", 0) or 0)
            covered = int(m.get("covered", 0) or 0)
            pct_val = m.get("percent")
            if pct_val is None:
                pct_val = (covered / total * 100.0) if total > 0 else 0.0
            return {"covered": covered, "total": total, "percent": round(float(pct_val), 2)}
        lines = norm("lines")
        funcs = norm("functions")
        branches = norm("branches")
        return {
            "layer": name,
            "tool": "cargo-llvm-cov",
            "status": "PASS" if lines["total"] > 0 else "ERROR",
            "detail": "" if lines["total"] > 0 else "No Rust lines measured",
            "files": files_count,
            "lines": lines,
            "functions": funcs,
            "branches": branches,
        }
    return data

def fmt_metric(m, min_pct, allow_na=False):
    total = int(m.get("total", 0) or 0)
    covered = int(m.get("covered", 0) or 0)
    pct = float(m.get("percent", 0.0) or 0.0)
    if total == 0:
        return "N/A" if allow_na else "0.00% (0/0)"
    floor_note = f" / min {min_pct:.1f}%" if enforce and min_pct > 0 else ""
    return f"{pct:.2f}% ({covered}/{total}{floor_note})"

rows = []
notes = []
failed = False

for name in ("rust", "web", "desktop"):
    if not summary_only and not run_flags[name]:
        continue
    data = load_layer(name)
    if data is None:
        if summary_only:
            rows.append(f"| {labels[name]} | - | - | - | - | MISSING |")
            notes.append(f"- **{name}**: `{name}-summary.json` not found in `{out_dir.name}/`.")
            failed = True
        continue

    status = data.get("status", "UNKNOWN")
    detail = data.get("detail", "")
    lines = data.get("lines", {})
    funcs = data.get("functions", {})
    branches = data.get("branches", {})
    files_count = int(data.get("files", 0) or 0)
    th = thresholds[name]

    breaches = []
    if status in ("PASS", "TEST_FAIL") and enforce and int(lines.get("total", 0) or 0) > 0:
        if th["lines"] > 0 and float(lines.get("percent", 0.0)) < th["lines"]:
            breaches.append(f"lines {lines['percent']:.2f}% < {th['lines']:.1f}%")
        if th["functions"] > 0 and float(funcs.get("percent", 0.0)) < th["functions"]:
            breaches.append(f"funcs {funcs['percent']:.2f}% < {th['functions']:.1f}%")
        if th["branches"] > 0 and int(branches.get("total", 0) or 0) > 0 and float(branches.get("percent", 0.0)) < th["branches"]:
            breaches.append(f"branches {branches['percent']:.2f}% < {th['branches']:.1f}%")

    if status == "PASS" and breaches:
        status = "BELOW_FLOOR"
        detail = ", ".join(breaches)
        failed = True
    elif status == "TEST_FAIL" and breaches:
        status = "TEST_FAIL+BELOW_FLOOR"
        detail = "; ".join(x for x in (detail, ", ".join(breaches)) if x)
        failed = True
    elif status != "PASS":
        failed = True

    if status in ("MISSING_TOOL", "BUILD_FAIL", "ERROR"):
        rows.append(f"| {labels[name]} | - | - | - | - | {status} |")
    else:
        rows.append(
            f"| {labels[name]} "
            f"| {fmt_metric(lines, th['lines'])} "
            f"| {fmt_metric(funcs, th['functions'])} "
            f"| {fmt_metric(branches, th['branches'], allow_na=(name == 'rust'))} "
            f"| {files_count} "
            f"| {status} |"
        )
    if detail:
        notes.append(f"- **{name}** ({status}): {detail}")
    scope = data.get("scope")
    if scope:
        notes.append(f"- **{name} scope**: `{scope}`")

md_lines = [
    "## Code Coverage Summary",
    "",
    "| Layer | Lines % | Functions % | Branches % | Files | Status |",
    "| --- | ---: | ---: | ---: | ---: | --- |",
    *rows,
]
if enforce:
    md_lines.extend([
        "",
        (
            f"Thresholds enforced: "
            f"Rust `L>={thresholds['rust']['lines']:.1f}% / F>={thresholds['rust']['functions']:.1f}% / B>={thresholds['rust']['branches']:.1f}% (if emitted)` · "
            f"Web `L>={thresholds['web']['lines']:.1f}% / F>={thresholds['web']['functions']:.1f}% / B>={thresholds['web']['branches']:.1f}%` · "
            f"Desktop `L>={thresholds['desktop']['lines']:.1f}% / F>={thresholds['desktop']['functions']:.1f}% / B>={thresholds['desktop']['branches']:.1f}%`"
        ),
    ])
if notes:
    md_lines.extend(["", *notes])
md_lines.append("")

md_text = "\n".join(md_lines)
summary_md.write_text(md_text, encoding="utf-8")
print("")
print(md_text)

if failed:
    sys.exit(1)
PY

if [[ -n "${GITHUB_STEP_SUMMARY:-}" && -f "$SUMMARY_MD" ]]; then
  cat "$SUMMARY_MD" >> "$GITHUB_STEP_SUMMARY"
fi

if [[ "$REPORT_RC" -ne 0 || "$OVERALL_RC" -ne 0 ]]; then
  exit 1
fi
