#!/usr/bin/env bash
# Dung: JIRA_URL=https://jira.example.com JIRA_PAT=... bash servers/jira-mcp/bench/bench-rs-vs-py.sh
# So jira-mcp (Rust, PAT qua header) voi mcp-atlassian (Python, uvx, PAT qua env) cung 1 user, cung Jira.
# Chi in so: thoi gian khoi dong, RSS, p50/p95, rps. Khong in PAT hay data Jira.
set -euo pipefail
: "${JIRA_PAT:?can JIRA_PAT trong env}"; export JIRA_PAT
HERE=$(cd "$(dirname "$0")" && pwd); ROOT=$(cd "$HERE/../../.." && pwd)
: "${JIRA_URL:?can JIRA_URL (base URL Jira Server/DC, https)}"
N=${N:-30}; CONC=${CONC:-8}
PIDS=(); trap 'kill "${PIDS[@]}" 2>/dev/null || true' EXIT

rss_tree() { # KiB cua pid + moi tien trinh con (uvx -> python)
  local total=0 p
  for p in $1 $(pgrep -P "$1" 2>/dev/null) $(for c in $(pgrep -P "$1" 2>/dev/null); do pgrep -P "$c"; done); do
    total=$((total + $(ps -o rss= -p "$p" 2>/dev/null || echo 0)))
  done
  echo $((total / 1024))
}
wait_up() { # in ms tu luc start toi khi /mcp tra HTTP bat ky
  local t0=$1 url=$2
  for _ in $(seq 1 600); do
    curl -s -o /dev/null -m 1 -X POST "$url" && { echo $(( $(python3 -c 'import time;print(int(time.time()*1000))') - t0 )); return; }
    sleep 0.1
  done; echo "timeout"; return 1
}
now_ms() { python3 -c 'import time;print(int(time.time()*1000))'; }

cargo build -q --release -p jira-mcp --manifest-path "$ROOT/Cargo.toml"
echo "binary: $(du -h "$ROOT/target/release/jira-mcp" | cut -f1)"

# Rust
t0=$(now_ms)
MCP_AUTH_MODE=user-credential MCP_ALLOWED_HOSTS=127.0.0.1,localhost MCP_BIND=127.0.0.1:9102 \
  JIRA_BASE_URL="$JIRA_URL" LOG=warn "$ROOT/target/release/jira-mcp" >/dev/null 2>&1 & PIDS+=($!); RS=$!
echo "rs  start_ms=$(wait_up "$t0" http://127.0.0.1:9102/mcp) rss_idle_mb=$(rss_tree $RS)"
echo "rs  $(python3 "$HERE/bench_client.py" --url http://127.0.0.1:9102/mcp --header-env X-Mcp-User-Credential=JIRA_PAT --n "$N" --conc "$CONC") rss_after_mb=$(rss_tree $RS)"

# Python mcp-atlassian (nhu user dang chay, chi Jira)
t0=$(now_ms)
JIRA_URL="$JIRA_URL" JIRA_PERSONAL_TOKEN="$JIRA_PAT" uvx mcp-atlassian --transport streamable-http \
  --host 127.0.0.1 --port 9101 >/dev/null 2>&1 & PIDS+=($!); PY=$!
echo "py  start_ms=$(wait_up "$t0" http://127.0.0.1:9101/mcp) rss_idle_mb=$(rss_tree $PY)"
# HTTP mode cua mcp-atlassian doi PAT o header moi request (Server/DC: "Token <PAT>").
export PY_AUTH="Token $JIRA_PAT"
echo "py  $(python3 "$HERE/bench_client.py" --url http://127.0.0.1:9101/mcp --header-env Authorization=PY_AUTH --n "$N" --conc "$CONC") rss_after_mb=$(rss_tree $PY)"
