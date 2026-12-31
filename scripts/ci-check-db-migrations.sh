#!/usr/bin/env bash
set -euo pipefail

export PATH="$HOME/.cargo/bin:$HOME/.local/bin:$PATH"

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

echo "==> [db-migrations] 1/4 Verify migration file ordering, naming, and SQLite/PostgreSQL parity"
python3 - <<'PY'
import pathlib
import re
import sys

sqlite_dir = pathlib.Path("crates/server/migrations/sqlite")
postgres_dir = pathlib.Path("crates/server/migrations/postgres")
migrations_rs = pathlib.Path("crates/server/src/db/migrations.rs")

if not sqlite_dir.is_dir() or not postgres_dir.is_dir():
    print("ERROR: Missing crates/server/migrations/{sqlite,postgres} directories", file=sys.stderr)
    sys.exit(1)

pat = re.compile(r"^(\d{4})_[a-z0-9_]+\.sql$")

def load_migrations(directory: pathlib.Path):
    files = sorted(p for p in directory.iterdir() if p.is_file())
    if not files:
        print(f"ERROR: No migration SQL files found in {directory}", file=sys.stderr)
        sys.exit(1)
    result = {}
    prev_num = 0
    for f in files:
        m = pat.match(f.name)
        if not m:
            print(f"ERROR: Invalid migration filename '{f}' (expected NNNN_snake_case.sql)", file=sys.stderr)
            sys.exit(1)
        num = int(m.group(1))
        if num in result:
            print(f"ERROR: Duplicate migration version {num:04d} in {directory}", file=sys.stderr)
            sys.exit(1)
        if num != prev_num + 1:
            print(
                f"ERROR: Non-contiguous migration sequence in {directory}: "
                f"expected {prev_num + 1:04d}, got {num:04d} ({f.name})",
                file=sys.stderr,
            )
            sys.exit(1)
        content = f.read_text(encoding="utf-8").strip()
        if not content:
            print(f"ERROR: Empty migration file '{f}'", file=sys.stderr)
            sys.exit(1)
        result[num] = (f, content)
        prev_num = num
    return result

sqlite_migs = load_migrations(sqlite_dir)
postgres_migs = load_migrations(postgres_dir)

if sorted(sqlite_migs.keys()) != sorted(postgres_migs.keys()):
    print(
        f"ERROR: SQLite/PostgreSQL migration version mismatch: "
        f"sqlite={sorted(sqlite_migs.keys())} postgres={sorted(postgres_migs.keys())}",
        file=sys.stderr,
    )
    sys.exit(1)

def extract_tables(sql: str):
    return set(re.findall(r"(?i)CREATE\s+TABLE\s+(?:IF\s+NOT\s+EXISTS\s+)?(\w+)", sql))

sqlite_tables = set()
postgres_tables = set()
for ver in sorted(sqlite_migs.keys()):
    sf, sc = sqlite_migs[ver]
    pf, pc = postgres_migs[ver]
    st = extract_tables(sc)
    pt = extract_tables(pc)
    if st != pt:
        print(
            f"ERROR: Table parity mismatch in migration {ver:04d} ({sf.name} vs {pf.name}): "
            f"sqlite_only={sorted(st - pt)} postgres_only={sorted(pt - st)}",
            file=sys.stderr,
        )
        sys.exit(1)
    sqlite_tables |= st
    postgres_tables |= pt

# Check Rust incremental migration extras parity (Sqlite vs Postgres branches)
m_src = migrations_rs.read_text(encoding="utf-8")
if "DbBackend::Sqlite(" not in m_src or "DbBackend::Postgres(" not in m_src:
    print("ERROR: migrations.rs missing Sqlite or Postgres branch", file=sys.stderr)
    sys.exit(1)
sqlite_branch, postgres_branch = m_src.split("DbBackend::Postgres(", 1)
extra_sqlite_tables = extract_tables(sqlite_branch)
extra_postgres_tables = extract_tables(postgres_branch)
# Exclude *_v2 temporary swap tables used only in SQLite table-rebuild migrations
extra_sqlite_perm = {t for t in extra_sqlite_tables if not t.endswith("_v2")}
extra_postgres_perm = {t for t in extra_postgres_tables if not t.endswith("_v2")}
if extra_sqlite_perm != extra_postgres_perm:
    print(
        f"ERROR: Incremental migration table mismatch in {migrations_rs}: "
        f"sqlite_only={sorted(extra_sqlite_perm - extra_postgres_perm)} "
        f"postgres_only={sorted(extra_postgres_perm - extra_sqlite_perm)}",
        file=sys.stderr,
    )
    sys.exit(1)

print(
    f"  [OK] {len(sqlite_migs)} migration version(s) ordered & matched "
    f"({len(sqlite_tables)} base tables + {len(extra_sqlite_perm)} incremental tables in parity)"
)
PY

echo "==> [db-migrations] 2/4 Verify fresh SQLite schema boot, idempotency, integrity & FK checks"
python3 - <<'PY'
import pathlib
import re
import sqlite3
import sys
import tempfile

sqlite_files = sorted(pathlib.Path("crates/server/migrations/sqlite").glob("*.sql"))
migrations_rs = pathlib.Path("crates/server/src/db/migrations.rs").read_text(encoding="utf-8")
sqlite_branch = migrations_rs.split("DbBackend::Postgres(", 1)[0]

# Extract literal SQL statements inside SQLite branch (skipping dynamic Rust templates and v2 swap SQL)
literal_stmts = []
for raw in re.findall(r'"((?:[^"\\]|\\.)*)"', sqlite_branch):
    stmt = raw.replace('\\"', '"').replace("\\n", "\n")
    upper = stmt.lstrip().upper()
    if not upper.startswith(("CREATE TABLE IF NOT EXISTS ", "CREATE INDEX IF NOT EXISTS ", "CREATE UNIQUE INDEX IF NOT EXISTS ")):
        continue
    if "_v2" in stmt:
        continue
    literal_stmts.append(stmt)

if not literal_stmts:
    print("ERROR: Failed to extract incremental SQLite DDL statements from migrations.rs", file=sys.stderr)
    sys.exit(1)

with tempfile.TemporaryDirectory(prefix="tp-ci-fresh-db-") as tmp:
    db_path = pathlib.Path(tmp) / "fresh.db"
    conn = sqlite3.connect(str(db_path))
    try:
        conn.execute("PRAGMA foreign_keys = ON;")
        # Pass 1: fresh apply
        for f in sqlite_files:
            conn.executescript(f.read_text(encoding="utf-8"))
        for stmt in literal_stmts:
            conn.execute(stmt)
        conn.commit()

        tables_pass1 = sorted(
            r[0] for r in conn.execute(
                "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'"
            ).fetchall()
        )
        if not tables_pass1:
            print("ERROR: Fresh SQLite DB created zero tables", file=sys.stderr)
            sys.exit(1)

        # Pass 2: idempotency re-apply
        for f in sqlite_files:
            conn.executescript(f.read_text(encoding="utf-8"))
        for stmt in literal_stmts:
            conn.execute(stmt)
        conn.commit()

        tables_pass2 = sorted(
            r[0] for r in conn.execute(
                "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'"
            ).fetchall()
        )
        if tables_pass1 != tables_pass2:
            print(f"ERROR: Table set drifted after re-applying migrations: {tables_pass1} vs {tables_pass2}", file=sys.stderr)
            sys.exit(1)

        integrity = conn.execute("PRAGMA integrity_check;").fetchall()
        if integrity != [("ok",)]:
            print(f"ERROR: PRAGMA integrity_check failed: {integrity}", file=sys.stderr)
            sys.exit(1)

        fk_violations = conn.execute("PRAGMA foreign_key_check;").fetchall()
        if fk_violations:
            print(f"ERROR: PRAGMA foreign_key_check failed: {fk_violations}", file=sys.stderr)
            sys.exit(1)

        print(
            f"  [OK] Fresh boot + idempotent re-apply succeeded "
            f"({len(tables_pass1)} tables, {len(literal_stmts)} incremental DDL statements, integrity=ok, fk=0)"
        )
    finally:
        conn.close()
PY

echo "==> [db-migrations] 3/4 Verify real Rust Store::connect & migration unit tests"
cargo test -p tieba-prime --lib round9_db_tests

echo "==> [db-migrations] 4/4 Verify legacy SQLite schema upgrade & idempotency via tieba-prime binary"
TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT_DIR/target}"
BIN_PATH=""
for candidate in "$TARGET_DIR/release/tieba-prime" "$TARGET_DIR/debug/tieba-prime"; do
  if [[ -x "$candidate" ]]; then
    BIN_PATH="$candidate"
    break
  fi
done
if [[ -z "$BIN_PATH" ]]; then
  cargo build -p tieba-prime --bin tieba-prime
  BIN_PATH="$TARGET_DIR/debug/tieba-prime"
fi

TMP_UPGRADE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/tp-ci-upgrade-XXXXXX")"
trap 'rm -rf "$TMP_UPGRADE_DIR"' EXIT
LEGACY_DB="$TMP_UPGRADE_DIR/legacy.db"
MASTER_KEY="ci-migration-test-master-key-0123456789abcdef"
LEGACY_BDUSS_ENC="$(node -e '
  const crypto = require("node:crypto");
  const key = crypto.createHash("sha256").update(process.argv[1]).digest();
  const iv = crypto.randomBytes(12);
  const cipher = crypto.createCipheriv("aes-256-gcm", key, iv);
  const ct = Buffer.concat([cipher.update("legacy-bduss-fixture", "utf8"), cipher.final(), cipher.getAuthTag()]);
  process.stdout.write(Buffer.concat([iv, ct]).toString("base64"));
' "$MASTER_KEY")"

python3 - "$LEGACY_DB" "$LEGACY_BDUSS_ENC" <<'PY'
import pathlib
import sqlite3
import sys

db_path = sys.argv[1]
bduss_enc = sys.argv[2]
schema = pathlib.Path("crates/server/migrations/sqlite/0001_init.sql").read_text(encoding="utf-8")

conn = sqlite3.connect(db_path)
try:
    conn.executescript(schema)
    # Replace bookmarks & read_history with legacy pre-account_id schemas
    conn.executescript("""
        DROP TABLE IF EXISTS bookmarks;
        CREATE TABLE bookmarks (
            tid INTEGER PRIMARY KEY,
            fid INTEGER NOT NULL,
            fname TEXT NOT NULL,
            title TEXT NOT NULL,
            author_name TEXT NOT NULL DEFAULT '',
            author_portrait TEXT NOT NULL DEFAULT '',
            last_floor INTEGER NOT NULL DEFAULT 1,
            last_page INTEGER NOT NULL DEFAULT 1,
            note TEXT NOT NULL DEFAULT '',
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );
        DROP TABLE IF EXISTS read_history;
        CREATE TABLE read_history (
            tid INTEGER PRIMARY KEY,
            fid INTEGER NOT NULL,
            fname TEXT NOT NULL,
            title TEXT NOT NULL,
            author_name TEXT NOT NULL DEFAULT '',
            last_page INTEGER NOT NULL DEFAULT 1,
            last_floor INTEGER NOT NULL DEFAULT 1,
            viewed_at TEXT NOT NULL
        );
    """)
    conn.execute(
        """
        INSERT INTO accounts (
            id, label, role, user_id, tieba_uid, user_name, nick_name, portrait,
            avatar_url, is_svip, max_block_days, status, is_default, bduss_enc,
            stoken_enc, last_checked_at, created_at
        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        """,
        (
            "legacy-acct-1", "Legacy Account", "manager", 10001, 10001, "legacy_user", "Legacy",
            "tb.1.legacy", "", 0, 10, "active", 1, bduss_enc, None, None, "2026-01-01T00:00:00Z",
        ),
    )
    conn.execute(
        """
        INSERT INTO bookmarks (
            tid, fid, fname, title, author_name, author_portrait, last_floor, last_page, note, created_at, updated_at
        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        """,
        (90001, 1001, "legacy_bar", "Legacy Bookmark", "author", "", 3, 1, "keep me", "2026-01-02T00:00:00Z", "2026-01-02T00:00:00Z"),
    )
    conn.execute(
        """
        INSERT INTO read_history (
            tid, fid, fname, title, author_name, last_page, last_floor, viewed_at
        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?)
        """,
        (90002, 1001, "legacy_bar", "Legacy History", "author", 2, 15, "2026-01-03T00:00:00Z"),
    )
    conn.commit()
finally:
    conn.close()
PY

# First boot upgrades legacy schema; second boot confirms upgrade idempotency.
# Use fixture mode with zero pending due tasks so it executes migrations cleanly and exits.
for pass in 1 2; do
  "$BIN_PATH" \
    --run-due-once \
    --mode desktop_local \
    --fixture-mode \
    --database-url "sqlite://${LEGACY_DB}?mode=rwc" \
    --master-key "$MASTER_KEY" \
    >"$TMP_UPGRADE_DIR/pass-${pass}.json"
done

python3 - "$LEGACY_DB" <<'PY'
import sqlite3
import sys

conn = sqlite3.connect(sys.argv[1])
try:
    bm_cols = [r[1] for r in conn.execute("PRAGMA table_info(bookmarks)").fetchall()]
    rh_cols = [r[1] for r in conn.execute("PRAGMA table_info(read_history)").fetchall()]
    if "account_id" not in bm_cols:
        print(f"ERROR: bookmarks missing account_id after upgrade: {bm_cols}", file=sys.stderr)
        sys.exit(1)
    if "account_id" not in rh_cols:
        print(f"ERROR: read_history missing account_id after upgrade: {rh_cols}", file=sys.stderr)
        sys.exit(1)

    bm_rows = conn.execute("SELECT account_id, tid, title FROM bookmarks").fetchall()
    rh_rows = conn.execute("SELECT account_id, tid, title FROM read_history").fetchall()
    if bm_rows != [("legacy-acct-1", 90001, "Legacy Bookmark")]:
        print(f"ERROR: bookmarks row corrupted during upgrade: {bm_rows}", file=sys.stderr)
        sys.exit(1)
    if rh_rows != [("legacy-acct-1", 90002, "Legacy History")]:
        print(f"ERROR: read_history row corrupted during upgrade: {rh_rows}", file=sys.stderr)
        sys.exit(1)

    integrity = conn.execute("PRAGMA integrity_check;").fetchall()
    if integrity != [("ok",)]:
        print(f"ERROR: Upgraded DB failed integrity_check: {integrity}", file=sys.stderr)
        sys.exit(1)

    fk_violations = conn.execute("PRAGMA foreign_key_check;").fetchall()
    if fk_violations:
        print(f"ERROR: Upgraded DB has FK violations: {fk_violations}", file=sys.stderr)
        sys.exit(1)

    print("  [OK] Legacy SQLite upgrade (pass 1 + idempotent pass 2) preserved rows with integrity=ok")
finally:
    conn.close()
PY

if [ -n "${TEST_POSTGRES_URL:-}" ]; then
  echo "==> [db-migrations] 5/5 Live PostgreSQL migration boot (x2 idempotency) & SQLite/PG schema parity"
  command -v psql >/dev/null 2>&1 || {
    echo "ERROR: TEST_POSTGRES_URL is set but 'psql' is not installed" >&2
    exit 1
  }
  cargo build -p tieba-prime --bin tieba-prime

  TMP_PG_DIR="$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/tp-ci-pg-XXXXXX")"
  PG_SERVER_PID=""
  stop_pg_server() {
    if [ -n "$PG_SERVER_PID" ] && kill -0 "$PG_SERVER_PID" 2>/dev/null; then
      kill "$PG_SERVER_PID" 2>/dev/null || true
      wait "$PG_SERVER_PID" 2>/dev/null || true
    fi
    PG_SERVER_PID=""
  }
  cleanup_pg() {
    stop_pg_server
    rm -rf "$TMP_PG_DIR"
  }
  trap cleanup_pg EXIT

  pick_port() {
    python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1]); s.close()'
  }

  boot_and_probe() {
    local label="$1"
    local db_url="$2"
    local token="ci-pg-smoke-token"
    local port
    port="$(pick_port)"
    local log_file="$TMP_PG_DIR/${label}.log"
    "$ROOT_DIR/target/debug/tieba-prime" \
      --host 127.0.0.1 \
      --port "$port" \
      --database-url "$db_url" \
      --mode desktop_local \
      --local-token "$token" \
      --master-key "ci-pg-master-key-0123456789abcdef" \
      --no-open >"$log_file" 2>&1 &
    PG_SERVER_PID=$!

    local ready=0
    for _ in $(seq 1 60); do
      if curl -fsS "http://127.0.0.1:${port}/api/health" >/dev/null 2>&1; then
        ready=1
        break
      fi
      if ! kill -0 "$PG_SERVER_PID" 2>/dev/null; then
        echo "ERROR: tieba-prime failed during ${label}" >&2
        cat "$log_file" >&2 || true
        exit 1
      fi
      sleep 0.25
    done
    if [ "$ready" -ne 1 ]; then
      echo "ERROR: tieba-prime timed out during ${label}" >&2
      cat "$log_file" >&2 || true
      exit 1
    fi

    local status
    status="$(curl -sS -o "$TMP_PG_DIR/${label}-sessions.json" -w '%{http_code}' \
      -H "Authorization: Bearer ${token}" \
      "http://127.0.0.1:${port}/api/assistant/sessions")"
    if [ "$status" != "200" ]; then
      echo "ERROR: [${label}] GET /api/assistant/sessions returned HTTP ${status} (expected 200)" >&2
      cat "$TMP_PG_DIR/${label}-sessions.json" >&2 || true
      cat "$log_file" >&2 || true
      exit 1
    fi
    echo "  [OK] ${label}: /api/health ok, /api/assistant/sessions -> HTTP 200"
    stop_pg_server
  }

  boot_and_probe "pg-pass1" "$TEST_POSTGRES_URL"
  boot_and_probe "pg-pass2-idempotent" "$TEST_POSTGRES_URL"
  SQLITE_PROBE_DB="$TMP_PG_DIR/sqlite-parity.db"
  boot_and_probe "sqlite-parity" "sqlite://${SQLITE_PROBE_DB}?mode=rwc"

  psql "$TEST_POSTGRES_URL" -At -F '|' -c \
    "SELECT table_name, column_name FROM information_schema.columns WHERE table_schema = 'public' ORDER BY table_name, column_name;" \
    > "$TMP_PG_DIR/pg_cols.txt"

  python3 - "$SQLITE_PROBE_DB" "$TMP_PG_DIR/pg_cols.txt" <<'PY'
import pathlib, sqlite3, sys

sqlite_db = sys.argv[1]
pg_cols_path = pathlib.Path(sys.argv[2])

pg_schema: dict[str, set[str]] = {}
for line in pg_cols_path.read_text(encoding="utf-8").splitlines():
    if not line.strip():
        continue
    table, col = line.split("|", 1)
    pg_schema.setdefault(table, set()).add(col)

conn = sqlite3.connect(sqlite_db)
try:
    sqlite_schema: dict[str, set[str]] = {}
    tables = [
        r[0]
        for r in conn.execute(
            "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' AND name NOT LIKE '%_fts' AND name NOT LIKE '%_fts_%' ORDER BY name"
        ).fetchall()
    ]
    for t in tables:
        cols = {r[1] for r in conn.execute(f'PRAGMA table_info("{t}")').fetchall()}
        sqlite_schema[t] = cols
finally:
    conn.close()

sqlite_tables = set(sqlite_schema)
pg_tables = set(pg_schema)
if sqlite_tables != pg_tables:
    print(
        f"ERROR: Live SQLite vs PostgreSQL table mismatch: "
        f"sqlite_only={sorted(sqlite_tables - pg_tables)} postgres_only={sorted(pg_tables - sqlite_tables)}",
        file=sys.stderr,
    )
    sys.exit(1)

col_diffs = []
for t in sorted(sqlite_tables):
    s_only = sorted(sqlite_schema[t] - pg_schema[t])
    p_only = sorted(pg_schema[t] - sqlite_schema[t])
    if s_only or p_only:
        col_diffs.append(f"  - {t}: sqlite_only={s_only} postgres_only={p_only}")
if col_diffs:
    print("ERROR: Live SQLite vs PostgreSQL column mismatch:", file=sys.stderr)
    print("\n".join(col_diffs), file=sys.stderr)
    sys.exit(1)

print(f"  [OK] Live SQLite vs PostgreSQL schema parity verified ({len(sqlite_tables)} tables, all columns match)")
PY
else
  echo "==> [db-migrations] 5/5 (skipped live PostgreSQL smoke: TEST_POSTGRES_URL not set)"
fi

echo "✅ Database migration checks passed!"
