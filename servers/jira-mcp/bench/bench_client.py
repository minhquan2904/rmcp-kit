#!/usr/bin/env python3
"""Goi 1 MCP server qua streamable HTTP, do latency tung tool. Chi in so (khong in data Jira, khong in header).

python3 bench_client.py --url http://127.0.0.1:9102/mcp --header-env X-Mcp-User-Credential=JIRA_PAT --n 30 --conc 8
"""
import argparse, json, os, statistics, sys, time, urllib.request
from concurrent.futures import ThreadPoolExecutor

CALLS = [
    ("jira_get_user_profile", {"user_identifier": "me"}),
    ("jira_search", {"jql": "assignee = currentUser() ORDER BY updated DESC", "limit": 10}),
]


def post(url, headers, body):
    req = urllib.request.Request(url, data=json.dumps(body).encode(), method="POST", headers={
        "content-type": "application/json", "accept": "application/json, text/event-stream", **headers})
    with urllib.request.urlopen(req, timeout=60) as r:
        raw = r.read().decode()
        sid = r.headers.get("mcp-session-id")
    if raw.lstrip().startswith("{"):
        msg = json.loads(raw)
    else:  # SSE: lay dong data cuoi
        datas = [l[5:].strip() for l in raw.splitlines() if l.startswith("data:")]
        msg = json.loads(datas[-1]) if datas else {}
    return msg, sid


def session(url, headers):
    init = {"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {
        "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "bench", "version": "0"}}}
    _, sid = post(url, headers, init)
    h = dict(headers)
    if sid:
        h["mcp-session-id"] = sid
        req = urllib.request.Request(url, data=json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}).encode(),
                                     method="POST", headers={"content-type": "application/json",
                                                             "accept": "application/json, text/event-stream", **h})
        urllib.request.urlopen(req, timeout=30).read()
    return h


def one(url, h, i, name, args):
    t = time.perf_counter()
    try:
        msg, _ = post(url, h, {"jsonrpc": "2.0", "id": i, "method": "tools/call", "params": {"name": name, "arguments": args}})
        ok = "result" in msg and not msg["result"].get("isError")
    except Exception:
        ok = False
    return (time.perf_counter() - t) * 1000, ok


def pct(xs, p):
    xs = sorted(xs)
    return round(xs[min(len(xs) - 1, int(len(xs) * p))], 1)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--url", required=True)
    ap.add_argument("--header-env", action="append", default=[], help="Header=ENVVAR (gia tri lay tu env, khong in)")
    ap.add_argument("--n", type=int, default=30)
    ap.add_argument("--conc", type=int, default=8)
    a = ap.parse_args()
    headers = {}
    for spec in a.header_env:
        k, env = spec.split("=", 1)
        headers[k] = os.environ[env]
    h = session(a.url, headers)
    out = {}
    for name, args in CALLS:
        one(a.url, h, 1, name, args)  # warm-up
        seq = [one(a.url, h, i, name, args) for i in range(a.n)]
        t = time.perf_counter()
        with ThreadPoolExecutor(a.conc) as ex:
            par = list(ex.map(lambda i: one(a.url, h, i, name, args), range(a.n)))
        wall = time.perf_counter() - t
        out[name] = {"p50": pct([x for x, _ in seq], .5), "p95": pct([x for x, _ in seq], .95),
                     "err": sum(not ok for _, ok in seq + par),
                     f"conc{a.conc}_p95": pct([x for x, _ in par], .95), f"conc{a.conc}_rps": round(a.n / wall, 1)}
    print(json.dumps(out))


if __name__ == "__main__":
    sys.exit(main())
