#!/usr/bin/env bash
# 标准化 T2-Live 真号只读与延迟基准脚本
#
# 安全铁律：
# 1. 强制从仓外私有环境文件加载登录态（默认 ~/.config/tieba-prime-test/live-account.env），
#    硬校验目录权限为 0700、文件权限为 0600，绝不把凭据写入仓库或报告。
# 2. 始终运行在临时独立数据目录上，且绝不设置写白名单（只读硬锁定）。
# 3. 结束时通过 trap 自动停止临时进程并删除临时数据目录。
# 4. 输出到 test-results/live-latency-baseline.json（可通过 TIEBA_PRIME_LIVE_OUT_JSON 覆盖）的结果严格脱敏。
set -euo pipefail
set +x

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
ENV_FILE="${TIEBA_PRIME_LIVE_ENV_FILE:-$HOME/.config/tieba-prime-test/live-account.env}"
ENV_DIR="$(dirname "$ENV_FILE")"
OUT_JSON="${TIEBA_PRIME_LIVE_OUT_JSON:-$ROOT_DIR/test-results/live-latency-baseline.json}"

# 1. 硬校验仓外私有环境文件权限
if [[ ! -d "$ENV_DIR" ]]; then
  echo "SKIP: 未找到仓外测试目录 $ENV_DIR（请在仓外创建 0700 目录与 0600 live-account.env 后重试）" >&2
  exit 0
fi
if [[ ! -f "$ENV_FILE" ]]; then
  echo "SKIP: 未找到仓外测试环境文件 $ENV_FILE" >&2
  exit 0
fi

# 确认 env 文件不在仓库目录内
REAL_ROOT="$(cd "$ROOT_DIR" && pwd -P)"
REAL_ENV="$(cd "$ENV_DIR" && pwd -P)/$(basename "$ENV_FILE")"
if [[ "$REAL_ENV" == "$REAL_ROOT/"* ]]; then
  echo "ERROR: 测试环境文件禁止位于仓库目录内: $REAL_ENV" >&2
  exit 1
fi

DIR_MODE="$(stat -c '%a' "$ENV_DIR" 2>/dev/null || stat -f '%Lp' "$ENV_DIR")"
FILE_MODE="$(stat -c '%a' "$ENV_FILE" 2>/dev/null || stat -f '%Lp' "$ENV_FILE")"
if [[ "$DIR_MODE" != "700" ]]; then
  echo "ERROR: $ENV_DIR 权限必须为 0700（当前 $DIR_MODE）" >&2
  exit 1
fi
if [[ "$FILE_MODE" != "600" ]]; then
  echo "ERROR: $ENV_FILE 权限必须为 0600（当前 $FILE_MODE）" >&2
  exit 1
fi

# 加载私有环境变量（关闭 xtrace，严禁回显凭据）
set +x
set -a
# shellcheck disable=SC1090
source "$ENV_FILE"
set +a

# 强制清空任何写白名单，确保本次真号演练只读硬锁定
unset TIEBA_PRIME_TEST_ALLOWED_FIDS || true
unset TIEBA_PRIME_TEST_ALLOWED_TARGETS || true

BIN_PATH="${TIEBA_PRIME_BIN:-$ROOT_DIR/target/release/tieba-prime}"
if [[ ! -x "$BIN_PATH" ]]; then
  BIN_PATH="$ROOT_DIR/target/debug/tieba-prime"
fi
if [[ ! -x "$BIN_PATH" ]]; then
  echo "ERROR: 未找到可执行 tieba-prime 核心程序（请先 cargo build --release -p tieba-prime-server）" >&2
  exit 1
fi

TMP_DATA_DIR="$(mktemp -d "${TMPDIR:-/tmp}/tieba-prime-live-ro.XXXXXX")"
PORT="${TIEBA_PRIME_LIVE_PORT:-18765}"
LOCAL_TOKEN="$(python3 -c 'import secrets; print(secrets.token_hex(24))')"
MASTER_KEY="$(python3 -c 'import secrets; print(secrets.token_hex(32))')"
SERVER_PID=""
SERVER_LOG="$TMP_DATA_DIR/server.log"

cleanup() {
  if [[ -n "$SERVER_PID" ]] && kill -0 "$SERVER_PID" 2>/dev/null; then
    kill "$SERVER_PID" 2>/dev/null || true
    for _ in $(seq 1 20); do
      if ! kill -0 "$SERVER_PID" 2>/dev/null; then
        break
      fi
      sleep 0.1
    done
    kill -9 "$SERVER_PID" 2>/dev/null || true
  fi
  rm -rf "$TMP_DATA_DIR"
}
trap cleanup EXIT INT TERM

echo "==> 启动临时只读 tieba-prime 核心 (127.0.0.1:$PORT)..."
TIEBA_PRIME_LOCAL_TOKEN="$LOCAL_TOKEN" \
TIEBA_PRIME_MASTER_KEY="$MASTER_KEY" \
"$BIN_PATH" --host 127.0.0.1 --port "$PORT" --data-dir "$TMP_DATA_DIR" \
  >"$SERVER_LOG" 2>&1 &
SERVER_PID=$!

# 等待 /api/health 就绪
READY=0
for _ in $(seq 1 60); do
  if ! kill -0 "$SERVER_PID" 2>/dev/null; then
    echo "ERROR: 临时核心进程提前退出" >&2
    exit 1
  fi
  if curl -sf -H "Authorization: Bearer $LOCAL_TOKEN" "http://127.0.0.1:$PORT/api/health" >/dev/null 2>&1; then
    READY=1
    break
  fi
  sleep 0.25
done
if [[ "$READY" != "1" ]]; then
  echo "ERROR: 等待临时核心 /api/health 超时" >&2
  exit 1
fi


echo "==> 执行 L1–L11 只读验证与冷/热延迟基准采集..."
python3 - "$PORT" "$LOCAL_TOKEN" "$OUT_JSON" <<'PY'
import datetime
import json
import math
import os
import pathlib
import sys
import time
import urllib.error
import urllib.parse
import urllib.request

port = int(sys.argv[1])
token = sys.argv[2]
out_path = pathlib.Path(sys.argv[3])
base_url = f"http://127.0.0.1:{port}"

bduss = (os.environ.get("TIEBA_PRIME_LIVE_BDUSS") or os.environ.get("TIEBA_PRIME_TEST_BDUSS") or "").strip()
stoken = (os.environ.get("TIEBA_PRIME_LIVE_STOKEN") or os.environ.get("TIEBA_PRIME_TEST_STOKEN") or "").strip()
target_fid = (os.environ.get("TIEBA_PRIME_LIVE_FID") or "").strip()
target_kw = (os.environ.get("TIEBA_PRIME_LIVE_KW") or "").strip()
search_q = (os.environ.get("TIEBA_PRIME_LIVE_QUERY") or "贴吧").strip()


def api_call(method: str, path: str, body=None, timeout: float = 40.0):
    url = f"{base_url}{path}"
    data = None
    headers = {"Authorization": f"Bearer {token}"}
    if body is not None:
        data = json.dumps(body).encode("utf-8")
        headers["Content-Type"] = "application/json"
    req = urllib.request.Request(url, data=data, headers=headers, method=method)
    t0 = time.perf_counter()
    try:
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            raw = resp.read().decode("utf-8", errors="replace")
            elapsed_ms = (time.perf_counter() - t0) * 1000.0
            try:
                parsed = json.loads(raw) if raw else {}
            except Exception:
                parsed = {}
            return resp.status, elapsed_ms, parsed, raw
    except urllib.error.HTTPError as e:
        raw = e.read().decode("utf-8", errors="replace")
        elapsed_ms = (time.perf_counter() - t0) * 1000.0
        try:
            parsed = json.loads(raw) if raw else {}
        except Exception:
            parsed = {}
        return e.code, elapsed_ms, parsed, raw
    except Exception as e:
        elapsed_ms = (time.perf_counter() - t0) * 1000.0
        return 0, elapsed_ms, {}, type(e).__name__


def pct(values, p):
    if not values:
        return None
    s = sorted(values)
    k = max(0, min(len(s) - 1, math.ceil(p / 100.0 * len(s)) - 1))
    return round(s[k], 1)


def measure(label: str, method: str, path: str, body=None, warm_runs: int = 3, timeout: float = 40.0):
    cold_status, cold_ms, cold_data, cold_raw = api_call(method, path, body, timeout=timeout)
    warm_samples = []
    for _ in range(warm_runs):
        _, wms, _, _ = api_call(method, path, body, timeout=timeout)
        warm_samples.append(round(wms, 1))
    entry = {
        "name": label,
        "method": method,
        "status": cold_status,
        "coldMs": round(cold_ms, 1),
        "warmSamplesMs": warm_samples,
        "p50Ms": pct(warm_samples, 50) if warm_samples else round(cold_ms, 1),
        "p95Ms": pct(warm_samples, 95) if warm_samples else round(cold_ms, 1),
        "hasReplacementChar": "\ufffd" in (cold_raw or ""),
    }
    return entry, cold_data, cold_raw


checks = []
benchmarks = []

# Health probe
b_health, _, _ = measure("health", "GET", "/api/health")
benchmarks.append(b_health)

# L1: 登录即返回（POST /api/accounts，对比 Round 6 基线 11300 ms）
account_id = None
if bduss:
    st, login_ms, acc_res, _ = api_call(
        "POST",
        "/api/accounts",
        {
            "label": "live-ro-temp",
            "role": "moderator",
            "bduss": bduss,
            "stoken": stoken or None,
        },
        timeout=35.0,
    )
    benchmarks.append({
        "name": "L1_login_instant",
        "method": "POST",
        "status": st,
        "coldMs": round(login_ms, 1),
        "warmSamplesMs": [],
        "p50Ms": round(login_ms, 1),
        "p95Ms": round(login_ms, 1),
        "hasReplacementChar": False,
    })
    if st in (200, 201) and isinstance(acc_res, dict):
        acc_data = acc_res.get("data") or {}
        account_id = acc_data.get("id")
        checks.append({
            "id": "L1",
            "label": "登录即返回（非阻塞同步）",
            "status": "PASS",
            "httpStatus": st,
            "coldMs": round(login_ms, 1),
        })
    else:
        checks.append({
            "id": "L1",
            "label": "登录即返回（非阻塞同步）",
            "status": "FAIL",
            "httpStatus": st,
            "coldMs": round(login_ms, 1),
        })
else:
    checks.append({
        "id": "L1",
        "label": "登录即返回（非阻塞同步）",
        "status": "SKIP",
        "note": "未配置 TIEBA_PRIME_LIVE_BDUSS 或 TIEBA_PRIME_TEST_BDUSS",
    })

def open_ws_with_ticket(timeout: float = 10.0):
    """使用 POST /api/auth/ws-ticket 建连最小 RFC 6455 WS 客户端（仅连接本地 127.0.0.1）。"""
    import base64
    import hashlib
    import os as _os
    import socket
    import struct

    st_t, _, t_res, _ = api_call("POST", "/api/auth/ws-ticket", timeout=10.0)
    if st_t != 200 or not isinstance(t_res, dict):
        return None
    ticket = (t_res.get("data") or {}).get("ticket")
    if not ticket:
        return None
    sock = socket.create_connection(("127.0.0.1", port), timeout=timeout)
    sock.settimeout(timeout)
    key = base64.b64encode(_os.urandom(16)).decode("ascii")
    path = f"/api/ws?ticket={urllib.parse.quote(str(ticket))}"
    handshake = (
        f"GET {path} HTTP/1.1\r\n"
        f"Host: 127.0.0.1:{port}\r\n"
        "Upgrade: websocket\r\n"
        "Connection: Upgrade\r\n"
        f"Sec-WebSocket-Key: {key}\r\n"
        "Sec-WebSocket-Version: 13\r\n\r\n"
    )
    sock.sendall(handshake.encode("ascii"))
    buf = b""
    while b"\r\n\r\n" not in buf:
        chunk = sock.recv(4096)
        if not chunk:
            sock.close()
            return None
        buf += chunk
    header_part, leftover = buf.split(b"\r\n\r\n", 1)
    first_line = header_part.split(b"\r\n", 1)[0].decode("ascii", errors="ignore")
    if " 101 " not in first_line:
        sock.close()
        return None
    return sock, leftover


def wait_forum_sync_done_ws(ws_state, account_id_str: str, trigger_ts: float, timeout: float = 45.0):
    """监听 forum_sync_progress 直到 done=true，返回后台完成耗时 (ms) 与事件相位；超时返回 None。"""
    import struct

    sock, buf = ws_state
    deadline = trigger_ts + timeout

    def read_exact(n: int):
        nonlocal buf
        while len(buf) < n:
            rem = deadline - time.perf_counter()
            if rem <= 0:
                return None
            sock.settimeout(min(5.0, rem))
            try:
                chunk = sock.recv(4096)
            except OSError:
                continue
            if not chunk:
                return None
            buf += chunk
        out = buf[:n]
        buf = buf[n:]
        return out

    try:
        while time.perf_counter() < deadline:
            hdr = read_exact(2)
            if not hdr:
                break
            opcode = hdr[0] & 0x0F
            masked = (hdr[1] & 0x80) != 0
            length = hdr[1] & 0x7F
            if length == 126:
                ext = read_exact(2)
                if not ext:
                    break
                length = struct.unpack("!H", ext)[0]
            elif length == 127:
                ext = read_exact(8)
                if not ext:
                    break
                length = struct.unpack("!Q", ext)[0]
            mask_key = read_exact(4) if masked else None
            if masked and not mask_key:
                break
            payload = read_exact(length) if length > 0 else b""
            if payload is None:
                break
            if masked and mask_key:
                payload = bytes(b ^ mask_key[i % 4] for i, b in enumerate(payload))
            if opcode == 0x8:  # close
                break
            if opcode == 0x9:  # ping -> masked pong (RFC 6455 client frame MUST be masked)
                import os as _os
                pong_len = min(len(payload), 125)
                pong_data = payload[:pong_len]
                mkey = _os.urandom(4)
                masked_pong = bytes(b ^ mkey[i % 4] for i, b in enumerate(pong_data))
                sock.sendall(bytes([0x8A, 0x80 | pong_len]) + mkey + masked_pong)
                continue
            if opcode != 0x1:  # text only
                continue
            try:
                msg = json.loads(payload.decode("utf-8", errors="replace"))
            except Exception:
                continue
            if not isinstance(msg, dict) or msg.get("type") != "forum_sync_progress":
                continue
            ev = msg.get("data") or {}
            if not isinstance(ev, dict):
                continue
            ev_acc = str(ev.get("account_id") or "")
            if ev_acc and ev_acc != account_id_str:
                continue
            if ev.get("done") is True:
                return round((time.perf_counter() - trigger_ts) * 1000.0, 1), str(ev.get("phase") or "done")
    finally:
        try:
            sock.close()
        except Exception:
            pass
    return None, None


# L2: 异步 sync-forums（对比 Round 6 基线 28820 ms；兼容 200 / 202 并双指标记录立即响应耗时 + WS 后台完成耗时）
if account_id:
    ws_conn = open_ws_with_ticket(timeout=10.0)
    sync_trigger_ts = time.perf_counter()
    st_sync, sync_ms, sync_res, _ = api_call(
        "POST",
        f"/api/accounts/{urllib.parse.quote(str(account_id))}/sync-forums",
        timeout=60.0,
    )
    bg_completion_ms = None
    sync_phase = None
    if st_sync in (200, 202) and ws_conn is not None:
        bg_completion_ms, sync_phase = wait_forum_sync_done_ws(
            ws_conn, str(account_id), sync_trigger_ts, timeout=45.0
        )
    elif ws_conn is not None:
        try:
            ws_conn[0].close()
        except Exception:
            pass
    if bg_completion_ms is None and st_sync in (200, 202):
        # WS 不可用或未收到完成事件时退化为轮询落库稳定，仍单独记录后台完成耗时
        deadline = time.time() + 45.0
        last_count = -1
        stable_ticks = 0
        while time.time() < deadline:
            st_f, _, f_res, _ = api_call("GET", "/api/forums")
            if st_f == 200 and isinstance(f_res, dict):
                f_items = f_res.get("data") or []
                if isinstance(f_items, list):
                    cur = len(f_items)
                    if cur > 0 and cur == last_count:
                        stable_ticks += 1
                        if stable_ticks >= 3:
                            bg_completion_ms = round((time.perf_counter() - sync_trigger_ts) * 1000.0, 1)
                            sync_phase = "polled_stable"
                            break
                    else:
                        stable_ticks = 0
                    last_count = cur
            time.sleep(1.5)
    benchmarks.append({
        "name": "L2_sync_forums_async",
        "method": "POST",
        "status": st_sync,
        "coldMs": round(sync_ms, 1),
        "warmSamplesMs": [],
        "p50Ms": round(sync_ms, 1),
        "p95Ms": round(sync_ms, 1),
        "backgroundCompletionMs": bg_completion_ms,
        "syncPhase": sync_phase,
        "hasReplacementChar": False,
    })
    checks.append({
        "id": "L2",
        "label": "异步 sync-forums 贴吧同步触发（含后台完成双指标）",
        "status": "PASS" if st_sync in (200, 202) else "FAIL",
        "httpStatus": st_sync,
        "coldMs": round(sync_ms, 1),
        "instantUnder100ms": sync_ms < 100.0,
        "backgroundCompletionMs": bg_completion_ms,
        "syncPhase": sync_phase,
    })
else:
    checks.append({"id": "L2", "label": "异步 sync-forums 贴吧同步触发（含后台完成双指标）", "status": "SKIP"})

# L3: 贴吧列表 / 主题帖 / 帖子楼层
b_forums, forums_res, _ = measure("L3_list_forums", "GET", "/api/forums")
benchmarks.append(b_forums)
fid = target_fid
managed_fid = ""
forum_count = 0
managed_count = 0
forum_name_for_replay = target_kw
if isinstance(forums_res, dict):
    items = (forums_res.get("data") or {}).get("items") if isinstance(forums_res.get("data"), dict) else forums_res.get("data")
    if isinstance(items, list):
        forum_count = len(items)
        managed_items = [x for x in items if isinstance(x, dict) and x.get("bawu_role") not in (None, "none", "")]
        managed_count = len(managed_items)
        if not fid:
            pick = managed_items[0] if managed_items else (items[0] if items else None)
            if isinstance(pick, dict):
                fid = str(pick.get("fid") or pick.get("id") or "")
                forum_name_for_replay = str(pick.get("fname") or "")
        if managed_items:
            managed_fid = str(managed_items[0].get("fid") or "")
            if not forum_name_for_replay:
                forum_name_for_replay = str(managed_items[0].get("fname") or "")
        elif not forum_name_for_replay and items and isinstance(items[0], dict):
            forum_name_for_replay = str(items[0].get("fname") or "")

first_tid = ""
first_portrait = ""
if fid:
    b_threads, threads_res, _ = measure("L3_list_threads", "GET", f"/api/forums/{urllib.parse.quote(fid)}/threads")
    benchmarks.append(b_threads)
    t_items = (threads_res.get("data") or {}).get("items") if isinstance(threads_res.get("data"), dict) else threads_res.get("data")
    if isinstance(t_items, list) and t_items:
        first_tid = str(t_items[0].get("tid") or t_items[0].get("id") or "")
        author = t_items[0].get("author") if isinstance(t_items[0], dict) else None
        if isinstance(author, dict):
            first_portrait = str(author.get("portrait") or "")
    l3_ok = b_forums["status"] == 200 and b_threads["status"] == 200
    b_posts = None
    if first_tid:
        b_posts, posts_res, _ = measure("L3_thread_posts", "GET", f"/api/threads/{urllib.parse.quote(first_tid)}")
        benchmarks.append(b_posts)
        l3_ok = l3_ok and b_posts["status"] == 200
        if not first_portrait and isinstance(posts_res, dict):
            p_data = posts_res.get("data") or {}
            if isinstance(p_data, dict):
                p_list = p_data.get("posts") or []
                if p_list and isinstance(p_list[0], dict):
                    first_portrait = str((p_list[0].get("author") or {}).get("portrait") or "")
    checks.append({
        "id": "L3",
        "label": "贴吧列表 / 主题帖 / 帖子楼层只读拉取",
        "status": "PASS" if l3_ok else "FAIL",
        "httpStatus": b_posts["status"] if b_posts else b_threads["status"],
        "forumCount": forum_count,
        "managedCount": managed_count,
    })
else:
    checks.append({
        "id": "L3",
        "label": "贴吧列表 / 主题帖 / 帖子楼层只读拉取",
        "status": "PASS" if b_forums["status"] == 200 else "FAIL",
        "httpStatus": b_forums["status"],
        "forumCount": forum_count,
        "managedCount": managed_count,
    })

# L4: 用户资料卡（对比 Round 6 基线 5500 ms）
if first_portrait:
    b_card, _, _ = measure("L4_user_card", "GET", f"/api/users/{urllib.parse.quote(first_portrait)}/card")
    benchmarks.append(b_card)
    checks.append({
        "id": "L4",
        "label": "用户资料卡冷热延迟",
        "status": "PASS" if b_card["status"] == 200 else "FAIL",
        "httpStatus": b_card["status"],
    })
else:
    b_search_u, _, _ = measure("L4_users_search", "GET", "/api/users/search?q=tieba")
    benchmarks.append(b_search_u)
    checks.append({
        "id": "L4",
        "label": "用户搜索只读兜底",
        "status": "PASS" if b_search_u["status"] == 200 else "FAIL",
        "httpStatus": b_search_u["status"],
    })

# L5: 消息回复 cid 解析完整性
b_replies, replies_res, _ = measure("L5_messages_replies", "GET", "/api/messages/replies?page=1")
benchmarks.append(b_replies)
reply_total = 0
reply_missing_cid = 0
if isinstance(replies_res, dict):
    r_data = replies_res.get("data")
    r_items = r_data.get("items") if isinstance(r_data, dict) else r_data
    if isinstance(r_items, list):
        reply_total = len(r_items)
        for item in r_items:
            if isinstance(item, dict) and item.get("is_floor") is True and not item.get("cid"):
                reply_missing_cid += 1
checks.append({
    "id": "L5",
    "label": "消息回复 cid 解析完整性",
    "status": "PASS" if b_replies["status"] == 200 else "FAIL",
    "httpStatus": b_replies["status"],
    "itemCount": reply_total,
    "missingFloorCidCount": reply_missing_cid,
})

# L6: 待办提醒 / 申诉列表冷热耗时
b_msg, _, _ = measure("L6_messages_summary", "GET", "/api/messages/summary")
benchmarks.append(b_msg)
l6_ok = b_msg["status"] == 200
if managed_fid:
    b_appeals, _, _ = measure("L6_list_appeals", "GET", f"/api/forums/{urllib.parse.quote(managed_fid)}/appeals")
    benchmarks.append(b_appeals)
    l6_ok = l6_ok and b_appeals["status"] == 200
checks.append({
    "id": "L6",
    "label": "待办提醒与申诉列表冷热耗时",
    "status": "PASS" if l6_ok else "FAIL",
    "httpStatus": b_msg["status"],
})

# L7: 封禁列表冷热耗时
if managed_fid:
    b_blocks, _, _ = measure("L7_list_blocks", "GET", f"/api/forums/{urllib.parse.quote(managed_fid)}/blocks")
    benchmarks.append(b_blocks)
    checks.append({
        "id": "L7",
        "label": "封禁列表冷热耗时",
        "status": "PASS" if b_blocks["status"] == 200 else "FAIL",
        "httpStatus": b_blocks["status"],
    })
else:
    checks.append({
        "id": "L7",
        "label": "封禁列表冷热耗时",
        "status": "SKIP",
        "note": "当前账号无管辖吧或尚未同步完成",
    })

# L8: 吧务日志（post & user — 重点验证从 Round 6 HTTP 500 修复为 HTTP 200 且零乱码）
if managed_fid:
    b_post_logs, pl_res, _ = measure(
        "L8_bawu_logs_post",
        "GET",
        f"/api/forums/{urllib.parse.quote(managed_fid)}/bawu-logs?kind=post&page=1",
    )
    b_user_logs, ul_res, _ = measure(
        "L8_bawu_logs_user",
        "GET",
        f"/api/forums/{urllib.parse.quote(managed_fid)}/bawu-logs?kind=user&page=1",
    )
    benchmarks.append(b_post_logs)
    benchmarks.append(b_user_logs)
    pl_count = len((pl_res.get("data") or [])) if isinstance(pl_res, dict) and isinstance(pl_res.get("data"), list) else 0
    ul_count = len((ul_res.get("data") or [])) if isinstance(ul_res, dict) and isinstance(ul_res.get("data"), list) else 0
    l8_ok = (
        b_post_logs["status"] == 200
        and b_user_logs["status"] == 200
        and not b_post_logs["hasReplacementChar"]
        and not b_user_logs["hasReplacementChar"]
    )
    checks.append({
        "id": "L8",
        "label": "吧务日志 GB18030 解码（post & user）",
        "status": "PASS" if l8_ok else "FAIL",
        "httpStatus": f"post:{b_post_logs['status']}/user:{b_user_logs['status']}",
        "postLogCount": pl_count,
        "userLogCount": ul_count,
        "hasReplacementChar": b_post_logs["hasReplacementChar"] or b_user_logs["hasReplacementChar"],
    })
else:
    checks.append({
        "id": "L8",
        "label": "吧务日志 GB18030 解码（post & user）",
        "status": "SKIP",
        "note": "当前账号无管辖吧",
    })

# L9: 搜帖只读接口
b_search_t, _, _ = measure(
    "L9_search_threads",
    "GET",
    f"/api/search/threads?q={urllib.parse.quote(search_q)}",
)
benchmarks.append(b_search_t)
checks.append({
    "id": "L9",
    "label": "搜帖只读接口",
    "status": "PASS" if b_search_t["status"] == 200 else "FAIL",
    "httpStatus": b_search_t["status"],
})

# L10: 整帖只读导出（MD / HTML / JSON）
if first_tid:
    exp_statuses = {}
    exp_sizes = {}
    for fmt in ("markdown", "html", "json"):
        st_e, e_ms, e_res, _ = api_call(
            "POST",
            f"/api/threads/{urllib.parse.quote(first_tid)}/export",
            {"format": fmt, "include_comments": True, "max_pages": 1},
            timeout=35.0,
        )
        exp_statuses[fmt] = st_e
        e_data = e_res.get("data") if isinstance(e_res, dict) else {}
        if isinstance(e_data, dict):
            exp_sizes[fmt] = e_data.get("bytes")
        benchmarks.append({
            "name": f"L10_export_{fmt}",
            "method": "POST",
            "status": st_e,
            "coldMs": round(e_ms, 1),
            "warmSamplesMs": [],
            "p50Ms": round(e_ms, 1),
            "p95Ms": round(e_ms, 1),
            "hasReplacementChar": False,
        })
    checks.append({
        "id": "L10",
        "label": "整帖只读导出（MD/HTML/JSON）",
        "status": "PASS" if all(v == 200 for v in exp_statuses.values()) else "FAIL",
        "httpStatus": f"md:{exp_statuses['markdown']}/html:{exp_statuses['html']}/json:{exp_statuses['json']}",
        "exportBytes": exp_sizes,
    })
else:
    checks.append({"id": "L10", "label": "整帖只读导出（MD/HTML/JSON）", "status": "SKIP"})

# L11: 20 帖规则回放只读演练
if fid and forum_name_for_replay:
    b_replay, _, _ = measure(
        "L11_replay_forum",
        "POST",
        "/api/rules/replay-forum",
        {"fid": int(fid), "forum_name": forum_name_for_replay, "limit": 20, "run_model_for_changed": False},
        warm_runs=0,
        timeout=45.0,
    )
    benchmarks.append(b_replay)
    checks.append({
        "id": "L11",
        "label": "20 帖规则回放只读演练",
        "status": "PASS" if b_replay["status"] == 200 else "FAIL",
        "httpStatus": b_replay["status"],
    })
else:
    checks.append({"id": "L11", "label": "20 帖规则回放只读演练", "status": "SKIP"})

report = {
    "generatedAt": datetime.datetime.now(datetime.timezone.utc).isoformat(),
    "mode": "read_only_hard_locked",
    "writeWhitelistConfigured": False,
    "targetForumConfigured": bool(fid or target_kw),
    "checks": checks,
    "benchmarks": benchmarks,
}

out_path.parent.mkdir(parents=True, exist_ok=True)
out_path.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")

print("\n| 检查项 | 名称 | 状态 | HTTP |")
print("| :--- | :--- | :--- | :--- |")
for c in checks:
    print(f"| {c['id']} | {c['label']} | {c['status']} | {c.get('httpStatus', '-')} |")

print("\n| 接口基准 | 方法 | 冷拉 (ms) | 热命中 p50 (ms) | 热命中 p95 (ms) | HTTP |")
print("| :--- | :--- | ---: | ---: | ---: | :--- |")
for b in benchmarks:
    print(f"| {b['name']} | {b['method']} | {b['coldMs']} | {b['p50Ms']} | {b['p95Ms']} | {b['status']} |")

print(f"\n✅ 已写入严格脱敏的只读基准报告: {out_path}")
if any(c["status"] == "FAIL" for c in checks):
    sys.exit(1)
PY
