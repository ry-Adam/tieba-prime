#!/usr/bin/env bash
set -euo pipefail

export PATH="$HOME/.cargo/bin:$HOME/.local/bin:$PATH"

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

echo "==> [api-compat] 1/4 Bidirectional route contract (apps/web/src/lib/api/*.ts <-> routes/mod.rs)"
python3 - <<'PY'
import pathlib
import re
import sys

def strip_comments(src: str) -> str:
    out = []
    i, n = 0, len(src)
    while i < n:
        ch = src[i]
        if ch in ("'", '"', "`"):
            q = ch
            out.append(ch)
            i += 1
            brace = 0
            while i < n:
                c = src[i]
                out.append(c)
                if c == "\\" and i + 1 < n:
                    i += 1
                    out.append(src[i])
                elif q == "`" and c == "$" and i + 1 < n and src[i + 1] == "{":
                    i += 1
                    out.append("{")
                    brace += 1
                elif q == "`" and brace > 0 and c == "{":
                    brace += 1
                elif q == "`" and brace > 0 and c == "}":
                    brace -= 1
                elif c == q and brace == 0:
                    i += 1
                    break
                i += 1
        elif ch == "/" and i + 1 < n and src[i + 1] == "/":
            i += 2
            while i < n and src[i] != "\n":
                i += 1
        elif ch == "/" and i + 1 < n and src[i + 1] == "*":
            i += 2
            while i + 1 < n and not (src[i] == "*" and src[i + 1] == "/"):
                if src[i] == "\n":
                    out.append("\n")
                i += 1
            i += 2
        else:
            out.append(ch)
            i += 1
    return "".join(out)

def read_balanced(src: str, start: int, open_ch: str, close_ch: str) -> int:
    depth = 1
    i, n = start, len(src)
    while i < n and depth > 0:
        ch = src[i]
        if ch in ("'", '"', "`"):
            q = ch
            i += 1
            brace = 0
            while i < n:
                c = src[i]
                if c == "\\" and i + 1 < n:
                    i += 2
                    continue
                if q == "`" and c == "$" and i + 1 < n and src[i + 1] == "{":
                    brace += 1
                    i += 2
                    continue
                if q == "`" and brace > 0 and c == "{":
                    brace += 1
                elif q == "`" and brace > 0 and c == "}":
                    brace -= 1
                elif c == q and brace == 0:
                    i += 1
                    break
                i += 1
            continue
        if ch == open_ch:
            depth += 1
        elif ch == close_ch:
            depth -= 1
        i += 1
    return i

def read_literal(src: str, idx: int):
    if idx >= len(src) or src[idx] not in ("'", '"', "`"):
        return None, idx
    q = src[idx]
    i = idx + 1
    chars = []
    while i < len(src):
        c = src[i]
        if c == "\\" and i + 1 < len(src):
            chars.append(src[i + 1])
            i += 2
            continue
        if q == "`" and c == "$" and i + 1 < len(src) and src[i + 1] == "{":
            j = read_balanced(src, i + 2, "{", "}")
            chars.append("{}")
            i = j
            continue
        if c == q:
            return "".join(chars), i + 1
        chars.append(c)
        i += 1
    return None, idx

def norm(path: str) -> str:
    path = path.split("?", 1)[0].split("#", 1)[0]
    path = re.sub(r"\{[^}]+\}", "{}", path)
    path = re.sub(r":[A-Za-z_][A-Za-z0-9_]*", "{}", path)
    if len(path) > 1 and path.endswith("/"):
        path = path[:-1]
    return path

def parse_backend_routes(src: str):
    routes = set()
    for m in re.finditer(r"\.route\s*\(", src):
        end = read_balanced(src, m.end(), "(", ")")
        body = src[m.end() : end - 1]
        pm = re.match(r'\s*"([^"]+)"\s*,', body)
        if not pm:
            continue
        full_path = pm.group(1)
        if not full_path.startswith("/api/"):
            continue
        handler = body[pm.end() :]
        methods = [meth.upper() for meth in re.findall(r"(?:^|[.,(\s:])(get|post|put|patch|delete)\s*\(", handler)]
        if not methods:
            print(f"ERROR: Could not extract HTTP methods for backend route '{full_path}'", file=sys.stderr)
            sys.exit(1)
        np = norm(full_path)
        for meth in methods:
            routes.add((meth, np))
    return routes

def parse_frontend_calls(src: str):
    calls = set()
    helper_methods = {
        "get": "GET",
        "getPage": "GET",
        "getOptional": "GET",
        "downloadText": "GET",
        "postDownloadZip": "POST",
        "postBinary": "POST",
        "streamAssistantSse": "POST",
        "post": "POST",
        "put": "PUT",
        "patch": "PATCH",
        "del": "DELETE",
    }

    def skip_ws(pos: int) -> int:
        while pos < len(src) and src[pos].isspace():
            pos += 1
        return pos

    # 1. request<T>('METHOD', '/api/...')
    for m in re.finditer(r"\brequest\b", src):
        pos = skip_ws(m.end())
        if pos < len(src) and src[pos] == "<":
            pos = skip_ws(read_balanced(src, pos + 1, "<", ">"))
        if pos >= len(src) or src[pos] != "(":
            continue
        pos = skip_ws(pos + 1)
        if pos >= len(src) or src[pos] not in ("'", '"', "`"):
            continue
        meth, pos = read_literal(src, pos)
        if not meth or not re.fullmatch(r"[A-Z]+", meth):
            continue
        pos = skip_ws(pos)
        if pos >= len(src) or src[pos] != ",":
            continue
        pos = skip_ws(pos + 1)
        path, _ = read_literal(src, pos)
        if path and path.startswith("/api/"):
            calls.add((meth, norm(path)))

    # 2. helper<T>('/api/...')
    helper_re = re.compile(r"\b(" + "|".join(helper_methods.keys()) + r")\b")
    for m in helper_re.finditer(src):
        pos = m.start()
        if pos > 0 and src[pos - 1] == ".":
            continue
        after = skip_ws(m.end())
        if after < len(src) and src[after] == "<":
            after = skip_ws(read_balanced(src, after + 1, "<", ">"))
        if after >= len(src) or src[after] != "(":
            continue
        after = skip_ws(after + 1)
        path, _ = read_literal(src, after)
        if path and path.startswith("/api/"):
            calls.add((helper_methods[m.group(1)], norm(path)))

    # 3. fetch(`${base}/api/...`, { method: 'POST' })
    for m in re.finditer(r"\bfetch\s*\(", src):
        pos = skip_ws(m.end())
        lit, end = read_literal(src, pos)
        if not lit:
            continue
        idx = lit.find("/api/")
        if idx == -1:
            continue
        call_end = read_balanced(src, m.end(), "(", ")")
        call_tail = src[end : call_end - 1]
        mm = re.search(r"\bmethod\s*:\s*['\"`]([A-Z]+)['\"`]", call_tail)
        meth = mm.group(1) if mm else "GET"
        path_part = lit[idx:]
        if not path_part.endswith("..."):
            calls.add((meth, norm(path_part)))

    # 4. URL constructors: return `${base}/api/...`
    for m in re.finditer(r"\breturn\s*(?=`)", src):
        lit, _ = read_literal(src, m.end())
        if not lit:
            continue
        idx = lit.find("/api/")
        if idx != -1 and not lit.endswith("..."):
            calls.add(("GET", norm(lit[idx:])))

    return calls

# Explicit allowlist for non-web-client / internal / alias routes.
BACKEND_ONLY_ALLOWLIST = {
    ("GET", "/api/ws"): "WebSocket endpoint built via eventStreamUrl()",
    ("POST", "/api/internal/desktop/account-cookies"): "Electron main-process internal endpoint",
    ("POST", "/api/auth/logout"): "Explicit session revocation endpoint for multi-client/external logout",
    ("POST", "/api/accounts/{}/sync-forums"): "Compatibility endpoint for manual managed-forum sync",
    ("POST", "/api/forums"): "RESTful bind-forum alias (frontend calls POST /api/forums/bind)",
    ("GET", "/api/threads/{}/posts"): "Thread posts alias (frontend calls GET /api/threads/{tid})",
    ("GET", "/api/patrol/state"): "Patrol state compatibility alias (frontend calls GET /api/patrol/status)",
    ("POST", "/api/patrol/state"): "Patrol state compatibility alias (frontend calls POST /api/patrol/pause)",
    ("GET", "/api/system/patrol-state"): "System patrol state compatibility alias",
    ("POST", "/api/system/patrol-state"): "System patrol state compatibility alias",
    ("POST", "/api/patrol/resume"): "Patrol resume endpoint (called by Electron main process)",
    ("POST", "/api/patrol/run/{}"): "Manual patrol trigger alias (frontend calls POST /api/patrol/trigger/{fid})",
    ("GET", "/api/models/routing"): "Reserved model routing config GET endpoint",
    ("PUT", "/api/models/routing"): "Reserved model routing config PUT endpoint",
    ("PUT", "/api/notifications/channels/{}"): "RESTful PUT update alias (frontend uses POST upsert)",
    ("PUT", "/api/notifications/routes/{}"): "RESTful PUT update alias (frontend uses POST upsert)",
    ("PUT", "/api/rules/cleaners/{}"): "RESTful PUT update alias (frontend uses POST upsert)",
    ("PUT", "/api/rules/lore/{}"): "RESTful PUT update alias (frontend uses POST upsert)",
    ("PUT", "/api/rules/presets/{}"): "RESTful PUT update alias (frontend uses POST upsert)",
    ("GET", "/api/media/avatar/{}"): "Avatar proxy endpoint referenced directly by <img> tags",
    ("POST", "/api/messages/official/read"): "Official notification read marker for external/multi-client callers",
    ("DELETE", "/api/archives/threads"): "Offline archive batch-clear endpoint (backend/AI API)",
    ("DELETE", "/api/archives/threads/{}"): "Offline archive single-thread delete endpoint (backend/AI API)",
    ("POST", "/api/batch-jobs/{}/cancel"): "Backend batch-job cancellation endpoint (maintenance)",
    ("DELETE", "/api/privacy/users/{}"): "Backend user-portrait privacy purge endpoint (privacy)",
    ("POST", "/api/system/retention/run"): "Backend retention policy trigger endpoint (maintenance)",
}

routes_file = pathlib.Path("crates/server/src/routes/mod.rs")
routes_src = strip_comments(routes_file.read_text(encoding="utf-8"))
backend_routes = parse_backend_routes(routes_src)
if not backend_routes:
    print("ERROR: No backend /api/ routes extracted from routes/mod.rs", file=sys.stderr)
    sys.exit(1)

api_dir = pathlib.Path("apps/web/src/lib/api")
api_files = sorted(api_dir.glob("*.ts"))
if not api_files:
    print("ERROR: No API client modules found under apps/web/src/lib/api/", file=sys.stderr)
    sys.exit(1)

frontend_calls = set()
for af in api_files:
    frontend_calls |= parse_frontend_calls(strip_comments(af.read_text(encoding="utf-8")))
barrel = pathlib.Path("apps/web/src/lib/api.ts")
if barrel.is_file():
    frontend_calls |= parse_frontend_calls(strip_comments(barrel.read_text(encoding="utf-8")))

if not frontend_calls:
    print("ERROR: No frontend /api/ calls extracted from apps/web/src/lib/api/*.ts", file=sys.stderr)
    sys.exit(1)

missing_in_backend = sorted(frontend_calls - backend_routes)
if missing_in_backend:
    print("ERROR: Frontend calls endpoint(s) missing from backend router:", file=sys.stderr)
    for meth, path in missing_in_backend:
        print(f"  [FRONT->BACK] {meth} {path}", file=sys.stderr)
    sys.exit(1)

untracked_backend = sorted(
    item for item in (backend_routes - frontend_calls) if item not in BACKEND_ONLY_ALLOWLIST
)
if untracked_backend:
    print(
        "ERROR: Backend route(s) not called in apps/web/src/lib/api/*.ts "
        "and not listed in BACKEND_ONLY_ALLOWLIST:",
        file=sys.stderr,
    )
    for meth, path in untracked_backend:
        print(f"  [BACK->FRONT] {meth} {path}", file=sys.stderr)
    sys.exit(1)

allowlisted_used = sum(1 for item in (backend_routes - frontend_calls) if item in BACKEND_ONLY_ALLOWLIST)
print(
    f"  [OK] {len(frontend_calls)} frontend call(s) across {len(api_files)} module(s) "
    f"matched {len(backend_routes)} backend route(s) ({allowlisted_used} allowlisted)"
)

print("==> [api-compat] 2/4 Verify docs/API_CONTRACT.md documented endpoints still exist")
contract_text = pathlib.Path("docs/API_CONTRACT.md").read_text(encoding="utf-8")
contract_routes = set()
for m in re.finditer(r"`(GET|POST|PUT|PATCH|DELETE)\s+(/api/[^`\s]+)`", contract_text):
    contract_routes.add((m.group(1), norm(m.group(2))))

if not contract_routes:
    print("ERROR: No endpoints parsed from docs/API_CONTRACT.md", file=sys.stderr)
    sys.exit(1)

missing_contract = sorted(contract_routes - backend_routes)
if missing_contract:
    print("ERROR: Contracted endpoint(s) in docs/API_CONTRACT.md were removed or changed:", file=sys.stderr)
    for meth, path in missing_contract:
        print(f"  [CONTRACT-DRIFT] {meth} {path}", file=sys.stderr)
    sys.exit(1)
print(f"  [OK] All {len(contract_routes)} documented contract endpoint(s) exist in router")
PY

echo "==> [api-compat] 3/4 Verify ts-rs generated DTO bindings exist and are in sync with crates/domain"
python3 - <<'PY'
import pathlib
import sys

gen_dir = pathlib.Path("apps/web/src/lib/types/generated")
if not gen_dir.is_dir():
    print(f"ERROR: Missing {gen_dir}", file=sys.stderr)
    sys.exit(1)

ts_files = sorted(gen_dir.glob("*.ts"))
if not ts_files:
    print(f"ERROR: No generated .ts files in {gen_dir}", file=sys.stderr)
    sys.exit(1)

required = [
    "Account.ts",
    "ActionConfirmCard.ts",
    "AssistantChatMessage.ts",
    "AssistantConfig.ts",
    "Forum.ts",
    "NotificationChannel.ts",
    "RulePreset.ts",
    "SystemHealth.ts",
    "ThreadDetail.ts",
    "WsEvent.ts",
]
present = {p.name for p in ts_files}
missing = [name for name in required if name not in present]
if missing:
    print(f"ERROR: Missing core generated DTO(s) in {gen_dir}: {missing}", file=sys.stderr)
    sys.exit(1)

empty = [p.name for p in ts_files if not p.read_text(encoding="utf-8").strip()]
if empty:
    print(f"ERROR: Empty generated DTO file(s): {empty}", file=sys.stderr)
    sys.exit(1)

print(f"  [OK] {len(ts_files)} committed generated TypeScript DTO file(s) present and non-empty")
PY

TMP_TS_DIR="$(mktemp -d "${TMPDIR:-/tmp}/tp-ci-tsrs-XXXXXX")"
trap 'rm -rf "$TMP_TS_DIR"' EXIT
TS_RS_EXPORT_DIR="$TMP_TS_DIR" cargo test -p tieba-prime-domain --lib >/dev/null
python3 - "$TMP_TS_DIR" "$ROOT_DIR/apps/web/src/lib/types/generated" <<'PY'
import pathlib
import sys

fresh_dir = pathlib.Path(sys.argv[1])
committed_dir = pathlib.Path(sys.argv[2])

fresh_files = {p.relative_to(fresh_dir).as_posix(): p for p in fresh_dir.rglob("*.ts")}
committed_files = {
    p.relative_to(committed_dir).as_posix(): p
    for p in committed_dir.rglob("*.ts")
    if p.name != "index.ts"
}

if not fresh_files:
    print("ERROR: ts-rs exported zero .ts files from tieba-prime-domain", file=sys.stderr)
    sys.exit(1)

only_fresh = sorted(set(fresh_files) - set(committed_files))
only_committed = sorted(set(committed_files) - set(fresh_files))
changed = []
for rel in sorted(set(fresh_files) & set(committed_files)):
    if fresh_files[rel].read_text(encoding="utf-8") != committed_files[rel].read_text(encoding="utf-8"):
        changed.append(rel)

if only_fresh or only_committed or changed:
    print("ERROR: Committed ts-rs DTO bindings drifted from crates/domain:", file=sys.stderr)
    if only_fresh:
        print(f"  Added in Rust (missing in repo): {only_fresh}", file=sys.stderr)
    if only_committed:
        print(f"  Removed in Rust (stale in repo): {only_committed}", file=sys.stderr)
    if changed:
        print(f"  Content changed: {changed}", file=sys.stderr)
    sys.exit(1)

print(f"  [OK] ts-rs bindings match crates/domain exactly ({len(fresh_files)} file(s))")
PY

echo "==> [api-compat] 4/4 Verify capability registry classifies 100% of /api/* routes without drift"
cargo test -p tieba-prime --lib capability_registry

echo "✅ API compatibility checks passed!"
