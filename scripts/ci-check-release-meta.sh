#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

echo "==> [release-meta] 1/5 Verify version parity across Cargo/Node/Tauri manifests (SSOT)"
python3 - <<'PY'
import json
import os
import pathlib
import re
import sys

def read_toml_version(path: pathlib.Path, section: str) -> str:
    text = path.read_text(encoding="utf-8")
    sec_re = re.compile(rf"(?m)^\[{re.escape(section)}\]\s*$")
    m = sec_re.search(text)
    if not m:
        raise SystemExit(f"ERROR: Missing [{section}] in {path}")
    rest = text[m.end():]
    next_sec = re.search(r"(?m)^\[", rest)
    block = rest[:next_sec.start()] if next_sec else rest
    vm = re.search(r'(?m)^version\s*=\s*"([^"]+)"\s*$', block)
    if not vm:
        raise SystemExit(f"ERROR: Missing version in [{section}] of {path}")
    return vm.group(1)

def read_json_version(path: pathlib.Path) -> str:
    data = json.loads(path.read_text(encoding="utf-8"))
    ver = data.get("version")
    if not isinstance(ver, str) or not ver.strip():
        raise SystemExit(f"ERROR: Missing version in {path}")
    return ver.strip()

versions = {
    "Cargo.toml [workspace.package]": read_toml_version(pathlib.Path("Cargo.toml"), "workspace.package"),
    "package.json": read_json_version(pathlib.Path("package.json")),
    "apps/web/package.json": read_json_version(pathlib.Path("apps/web/package.json")),
    "apps/desktop/package.json": read_json_version(pathlib.Path("apps/desktop/package.json")),
    "apps/mobile/src-tauri/tauri.conf.json": read_json_version(pathlib.Path("apps/mobile/src-tauri/tauri.conf.json")),
    "apps/mobile/src-tauri/Cargo.toml [package]": read_toml_version(pathlib.Path("apps/mobile/src-tauri/Cargo.toml"), "package"),
}

unique = sorted(set(versions.values()))
for source, ver in versions.items():
    print(f"  - {source}: {ver}")

if len(unique) != 1:
    print(f"ERROR: Version mismatch across manifests: {unique}", file=sys.stderr)
    sys.exit(1)

canonical = unique[0]
if not re.match(r"^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?$", canonical):
    print(f"ERROR: Invalid semver version '{canonical}'", file=sys.stderr)
    sys.exit(1)

tag = os.environ.get("RELEASE_TAG", "").strip()
if not tag and os.environ.get("GITHUB_REF", "").startswith("refs/tags/v"):
    tag = os.environ.get("GITHUB_REF_NAME", "").strip()
if tag:
    expected = tag[1:] if tag.startswith("v") else tag
    if expected != canonical:
        print(
            f"ERROR: Release tag '{tag}' (expected '{expected}') does not match manifest version '{canonical}'",
            file=sys.stderr,
        )
        sys.exit(1)
    print(f"  [OK] Tag '{tag}' matches canonical version '{canonical}'")
else:
    print(f"  [OK] All manifests match canonical version '{canonical}'")
PY

echo "==> [release-meta] 2/5 Verify packageManager (pnpm) and Node version parity"
python3 - <<'PY'
import json
import pathlib
import re
import sys

root_pkg = json.loads(pathlib.Path("package.json").read_text(encoding="utf-8"))
pm = root_pkg.get("packageManager", "")
m = re.match(r"^pnpm@([0-9]+\.[0-9]+\.[0-9]+)$", pm)
if not m:
    print(f"ERROR: Root package.json must declare packageManager as 'pnpm@X.Y.Z', got '{pm}'", file=sys.stderr)
    sys.exit(1)
pnpm_ver = m.group(1)
print(f"  - Canonical packageManager: pnpm@{pnpm_ver}")

# Check deploy/Dockerfile pnpm + Node major
dockerfile = pathlib.Path("deploy/Dockerfile").read_text(encoding="utf-8")
dm_pnpm = re.search(r"corepack\s+prepare\s+pnpm@([0-9]+\.[0-9]+\.[0-9]+)", dockerfile)
if not dm_pnpm or dm_pnpm.group(1) != pnpm_ver:
    found = dm_pnpm.group(1) if dm_pnpm else "<missing>"
    print(f"ERROR: deploy/Dockerfile pnpm version '{found}' != package.json '{pnpm_ver}'", file=sys.stderr)
    sys.exit(1)

dm_node = re.search(r"(?m)^FROM\s+node:([0-9]+)(?:[.-][^\s]+)?\s+AS\s+web-builder", dockerfile)
if not dm_node:
    print("ERROR: Could not find Node builder base image in deploy/Dockerfile", file=sys.stderr)
    sys.exit(1)
node_major = dm_node.group(1)
print(f"  - Canonical Node major: {node_major}")

# Check scripts fallback pnpm versions
for script_name in ("scripts/build-desktop.sh", "scripts/build-lite.sh", "scripts/build-android.sh", "scripts/fast-verify.sh"):
    p = pathlib.Path(script_name)
    if not p.is_file():
        continue
    text = p.read_text(encoding="utf-8")
    for found in re.findall(r"pnpm@([0-9]+\.[0-9]+\.[0-9]+)", text):
        if found != pnpm_ver:
            print(f"ERROR: {script_name} references pnpm@{found} != package.json pnpm@{pnpm_ver}", file=sys.stderr)
            sys.exit(1)

# Check .github/workflows/*.yml pnpm & node-version consistency
wf_errors = []
for wf in sorted(pathlib.Path(".github/workflows").glob("*.yml")):
    text = wf.read_text(encoding="utf-8")
    # pnpm/action-setup explicit version lines
    for pm_match in re.finditer(r"pnpm/action-setup@[^\n]+\n(?:[ \t]+[^\n]+\n)*?[ \t]+version:\s*['\"]?([0-9]+\.[0-9]+\.[0-9]+)['\"]?", text):
        found = pm_match.group(1)
        if found != pnpm_ver:
            wf_errors.append(f"{wf}: pnpm/action-setup version '{found}' != '{pnpm_ver}'")
    for nv_match in re.finditer(r"(?m)^[ \t]+node-version:\s*['\"]?([0-9]+)(?:\.[0-9.]+)?['\"]?\s*$", text):
        found = nv_match.group(1)
        if found != node_major:
            wf_errors.append(f"{wf}: node-version '{found}' != Dockerfile Node major '{node_major}'")

if wf_errors:
    for err in wf_errors:
        print(f"ERROR: {err}", file=sys.stderr)
    sys.exit(1)

print(f"  [OK] pnpm@{pnpm_ver} and Node {node_major} aligned across package.json, Dockerfile, scripts, and workflows")
PY

echo "==> [release-meta] 3/5 Verify markdown relative links and #anchors"
python3 - <<'PY'
import pathlib
import re
import sys
import urllib.parse

root = pathlib.Path(".").resolve()

targets = []
for name in ("README.md", "SECURITY.md", "CHANGELOG.md"):
    p = pathlib.Path(name)
    if p.is_file():
        targets.append(p)
if pathlib.Path("docs").is_dir():
    targets.extend(sorted(pathlib.Path("docs").rglob("*.md")))

heading_cache: dict[pathlib.Path, set[str]] = {}

def strip_fenced_code(text: str) -> str:
    lines = []
    fence = None
    for line in text.splitlines():
        m = re.match(r"^[ \t]{0,3}(`{3,}|~{3,})", line)
        if m:
            tok = m.group(1)
            if fence is None:
                fence = tok[0]
                lines.append("")
                continue
            elif tok[0] == fence:
                fence = None
                lines.append("")
                continue
        lines.append("" if fence is not None else line)
    return "\n".join(lines)

def slugify_heading(raw: str) -> str:
    # Strip inline links/images/formatting to approximate GitHub heading anchors.
    s = re.sub(r"`([^`]*)`", r"\1", raw)
    s = re.sub(r"\[([^\]]+)\]\([^)]*\)", r"\1", s)
    s = re.sub(r"<[^>]+>", "", s)
    s = s.strip().lower()
    # Keep Unicode word chars (including CJK), spaces, hyphens, underscores.
    s = re.sub(r"[^\w\s-]", "", s, flags=re.UNICODE)
    s = re.sub(r"\s+", "-", s)
    s = re.sub(r"-+", "-", s).strip("-")
    return s

def anchors_for(md_path: pathlib.Path) -> set[str]:
    resolved = md_path.resolve()
    if resolved in heading_cache:
        return heading_cache[resolved]
    anchors: set[str] = set()
    counts: dict[str, int] = {}
    text = strip_fenced_code(resolved.read_text(encoding="utf-8", errors="ignore"))
    for line in text.splitlines():
        hm = re.match(r"^[ \t]{0,3}#{1,6}[ \t]+(.+?)(?:[ \t]+#+)?[ \t]*$", line)
        if hm:
            base = slugify_heading(hm.group(1))
            if not base:
                continue
            idx = counts.get(base, 0)
            counts[base] = idx + 1
            anchors.add(base if idx == 0 else f"{base}-{idx}")
        for id_m in re.finditer(r'(?:id|name)=["\']([^"\']+)["\']', line):
            anchors.add(id_m.group(1).lower())
    heading_cache[resolved] = anchors
    return anchors

link_re = re.compile(r"!?\[[^\]]*\]\(([^)\s]+)(?:\s+[\"'][^\"']*[\"'])?\)")
errors = []

for md in targets:
    cleaned = strip_fenced_code(md.read_text(encoding="utf-8", errors="ignore"))
    for lineno, line in enumerate(cleaned.splitlines(), start=1):
        # Strip inline code spans before scanning links
        line_no_code = re.sub(r"`[^`]*`", "", line)
        for m in link_re.finditer(line_no_code):
            raw_href = m.group(1).strip().strip("<>")
            if not raw_href:
                continue
            lower = raw_href.lower()
            if lower.startswith(("http://", "https://", "mailto:", "data:", "tel:", "javascript:")):
                continue
            path_part, _, frag = raw_href.partition("#")
            path_part = urllib.parse.unquote(path_part)
            frag = urllib.parse.unquote(frag).lower()
            if path_part == "":
                target = md
            elif path_part.startswith("/"):
                target = root / path_part.lstrip("/")
            else:
                target = (md.parent / path_part)
            try:
                target_resolved = target.resolve()
            except OSError:
                errors.append(f"{md}:{lineno}: invalid link target '{raw_href}'")
                continue
            if not target_resolved.exists():
                errors.append(f"{md}:{lineno}: broken relative link '{raw_href}' -> {target}")
                continue
            if frag and target_resolved.is_file() and target_resolved.suffix.lower() == ".md":
                anchors = anchors_for(target_resolved)
                if frag not in anchors:
                    errors.append(f"{md}:{lineno}: missing anchor '#{frag}' in '{raw_href}'")

if errors:
    print("ERROR: Broken markdown link(s) or anchor(s):", file=sys.stderr)
    for e in errors:
        print(f"  - {e}", file=sys.stderr)
    sys.exit(1)

print(f"  [OK] Checked {len(targets)} markdown document(s); zero broken relative links or anchors")
PY

echo "==> [release-meta] 4/5 Lightweight secret-leak guard (tracked files, redacted)"
python3 - <<'PY'
import pathlib
import re
import subprocess
import sys

RULES = [
    ("SEC-01", re.compile(r"BDUSS=([A-Za-z0-9_-]{30,})")),
    ("SEC-02", re.compile(r"STOKEN=([A-Za-z0-9_-]{30,})")),
    ("SEC-03", re.compile(r"\b(sk-(?:proj-|ant-)?[A-Za-z0-9_-]{24,})")),
    ("SEC-04", re.compile(r"\b(AIza[0-9A-Za-z_-]{35})\b")),
    ("SEC-05", re.compile(r"(-----BEGIN (?:RSA |EC |OPENSSH |DSA )?PRIVATE KEY-----)")),
    ("SEC-06", re.compile(r"\b(gh[pousr]_[A-Za-z0-9]{36,})\b")),
]
SAFE_MARKERS = ("example", "fixture", "dummy", "fake", "placeholder", "sentinel", "demo_", "test_", "xxxx", "redacted")
SKIP_EXTS = (".png", ".jpg", ".jpeg", ".gif", ".webp", ".ico", ".woff", ".woff2", ".ttf", ".lock", ".pdf", ".zip", ".apk", ".exe")

proc = subprocess.run(
    ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard"],
    check=True,
    capture_output=True,
)

findings = []
scanned = 0
for raw_path in proc.stdout.split(b"\0"):
    if not raw_path:
        continue
    path = raw_path.decode("utf-8", errors="replace")
    lower = path.lower()
    if lower.endswith(SKIP_EXTS) or "target/" in path or "node_modules/" in path:
        continue
    p = pathlib.Path(path)
    if not p.is_file():
        continue
    scanned += 1
    try:
        data = p.read_bytes()
    except OSError:
        continue
    if len(data) > 2 * 1024 * 1024 or b"\0" in data[:4096]:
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

print(f"  [OK] Scanned {scanned} file(s); zero secret patterns matched")
PY

echo "==> [release-meta] 5/5 Verify key documentation counts & security facts against source (doc-drift guard)"
python3 - <<'PY'
import pathlib
import re
import sys

errors = []

# 1. AI assistant structured tool count (tools_catalog.rs + tools_catalog_ext.rs)
def count_tool_specs(path: str) -> int:
    text = pathlib.Path(path).read_text(encoding="utf-8")
    return len(re.findall(r'(?<!fn\s)\bspec\s*\(\s*"[^"]+"', text))

tools_main = count_tool_specs("crates/engine/src/assistant/tools_catalog.rs")
tools_ext = count_tool_specs("crates/engine/src/assistant/tools_catalog_ext.rs")
tools_total = tools_main + tools_ext

readme_text = pathlib.Path("README.md").read_text(encoding="utf-8")
m_readme_tools = re.search(r"(\d+)\s*个结构化工具", readme_text)
if not m_readme_tools or int(m_readme_tools.group(1)) != tools_total:
    got = m_readme_tools.group(1) if m_readme_tools else "<missing>"
    errors.append(f"README.md tool count '{got}' != source ({tools_total})")

engine_spec_text = pathlib.Path("docs/ENGINE_SPEC.md").read_text(encoding="utf-8")
m_eng_tools = re.search(r"\*\*(\d+)\s+structured tools\*\*", engine_spec_text)
if not m_eng_tools or int(m_eng_tools.group(1)) != tools_total:
    got = m_eng_tools.group(1) if m_eng_tools else "<missing>"
    errors.append(f"docs/ENGINE_SPEC.md tool count '{got}' != source ({tools_total})")
m_eng_split = re.search(r"tools_catalog\.rs`\s*\((\d+)\s+specs\)\s+and\s+`tools_catalog_ext\.rs`\s*\((\d+)\s+specs\)", engine_spec_text)
if not m_eng_split or (int(m_eng_split.group(1)), int(m_eng_split.group(2))) != (tools_main, tools_ext):
    got = f"{m_eng_split.group(1)}+{m_eng_split.group(2)}" if m_eng_split else "<missing>"
    errors.append(f"docs/ENGINE_SPEC.md tool split '{got}' != source ({tools_main}+{tools_ext})")

# 2. Backend /api/* route path count (routes/mod.rs)
routes_text = pathlib.Path("crates/server/src/routes/mod.rs").read_text(encoding="utf-8")
route_paths = len(re.findall(r'\.route\(\s*"(/api/[^"]+)"', routes_text))

api_contract_text = pathlib.Path("docs/API_CONTRACT.md").read_text(encoding="utf-8")
m_contract_routes = re.search(r"共注册\s*(\d+)\s*条\s*`/api/\*`\s*路径", api_contract_text)
if not m_contract_routes or int(m_contract_routes.group(1)) != route_paths:
    got = m_contract_routes.group(1) if m_contract_routes else "<missing>"
    errors.append(f"docs/API_CONTRACT.md route path count '{got}' != source ({route_paths})")

server_spec_text = pathlib.Path("docs/SERVER_SPEC.md").read_text(encoding="utf-8")
m_server_routes = re.search(r"(\d+)-path\s+\(\d+-method\)\s+Axum router", server_spec_text)
if not m_server_routes or int(m_server_routes.group(1)) != route_paths:
    got = m_server_routes.group(1) if m_server_routes else "<missing>"
    errors.append(f"docs/SERVER_SPEC.md route path count '{got}' != source ({route_paths})")

# 3. SQLite table count (sqlite/0001_init.sql U db/migrations.rs)
def extract_tables(path: str) -> set[str]:
    text = pathlib.Path(path).read_text(encoding="utf-8")
    return set(re.findall(r"CREATE TABLE IF NOT EXISTS\s+([a-zA-Z0-9_]+)", text, re.I))

sqlite_tables = extract_tables("crates/server/migrations/sqlite/0001_init.sql") | extract_tables("crates/server/src/db/migrations.rs")
m_server_tables = re.search(r"## Database Schema \((\d+) Tables\)", server_spec_text)
if not m_server_tables or int(m_server_tables.group(1)) != len(sqlite_tables):
    got = m_server_tables.group(1) if m_server_tables else "<missing>"
    errors.append(f"docs/SERVER_SPEC.md table count '{got}' != source ({len(sqlite_tables)})")

# 4. Security & architecture factual guards across repository docs
if re.search(r"optional\s+admin\s+password", server_spec_text, re.I):
    errors.append("docs/SERVER_SPEC.md must not describe cloud admin password as optional (fail-closed auth)")
for doc_path in [pathlib.Path("README.md"), pathlib.Path("CONTRIBUTING.md"), pathlib.Path("SECURITY.md"), *sorted(pathlib.Path("docs").rglob("*.md"))]:
    if doc_path.is_file() and "apps/mobile/src-tauri/src/bridge.rs" in doc_path.read_text(encoding="utf-8", errors="ignore"):
        errors.append(f"{doc_path} references nonexistent apps/mobile/src-tauri/src/bridge.rs (use lib.rs)")

if errors:
    print("ERROR: Documentation drift detected:", file=sys.stderr)
    for err in errors:
        print(f"  - {err}", file=sys.stderr)
    sys.exit(1)

print(
    f"  [OK] Docs aligned with source: {tools_total} tools ({tools_main}+{tools_ext}), "
    f"{route_paths} /api/* route paths, {len(sqlite_tables)} SQLite tables, security facts verified"
)
PY

echo "✅ Release metadata checks passed!"
