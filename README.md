# rmcp-kit

A small kit for building [MCP](https://modelcontextprotocol.io) servers in Rust on top of
[`rmcp`](https://crates.io/crates/rmcp). It handles the parts every server repeats, so a new
server only writes its own tools.

`rmcp-kit` gives you:

- **One entry point**: `rmcp_kit::run::main` runs the server over streamable HTTP (default),
  stdio (`--stdio`) or as a `healthcheck` command for containers.
- **Auth for HTTP**: a bearer token read from a file (compared in constant time), or a per-user
  credential header passed through to the backend (`MCP_AUTH_MODE=user-credential`).
- **Safe defaults**: stateless HTTP (no session growth), a `Host` allowlist, a concurrency limit
  and a 1 MiB body limit.
- **Telemetry**: one JSON log line per tool call (tool, user, outcome, duration), and an
  optional JSONL event file with a request id, argument hash and client name. Secret-looking
  arguments are redacted.
- **Errors**: `ToolFailure` and `InputError` turn domain errors into MCP tool errors with a
  stable code.
- **Test helpers** (feature `testing`): an in-process MCP client, `call_tool`, `assert_tools`,
  an HTTP helper and a check that the domain layer stays free of infrastructure imports.

`servers/runbook-mcp` is a complete example: it serves Markdown runbooks from a folder with three
read-only tools (`list_runbooks`, `get_runbook`, `search_runbooks`).

## Quick start

Requires Rust 1.96 (pinned in `rust-toolchain.toml`).

```sh
cargo test --workspace

# stdio, e.g. for a local MCP client
RUNBOOK_ROOT=servers/runbook-mcp/example-runbooks cargo run -p runbook-mcp -- --stdio

# HTTP on 127.0.0.1:8000 with a bearer token
printf 'change-me-to-a-long-random-token' > /tmp/mcp-token
RUNBOOK_ROOT=servers/runbook-mcp/example-runbooks \
MCP_TOKEN_FILE=/tmp/mcp-token \
MCP_ALLOWED_HOSTS=localhost,127.0.0.1 \
MCP_BIND=127.0.0.1:8000 \
cargo run -p runbook-mcp
```

## Configuration (HTTP mode)

| Variable | Default | Meaning |
|---|---|---|
| `MCP_AUTH_MODE` | `bearer` | `bearer` or `user-credential` |
| `MCP_TOKEN_FILE` | — | Token file, required in `bearer` mode |
| `MCP_ALLOWED_HOSTS` | — | Comma-separated `Host` values to accept, required |
| `MCP_BIND` | `0.0.0.0:8000` | Listen address |
| `MCP_MAX_INFLIGHT` | `16` | Concurrent requests |
| `MCP_EVENT_LOG_DIR` | — | If set, write one JSONL event per tool call here |
| `MCP_TRACE_INPUT_UNTIL` | — | RFC 3339 time; until then events include the (redacted) tool input |

Headers read in HTTP mode:

- `Authorization: Bearer <token>` in `bearer` mode.
- `X-Mcp-User-Credential` in `user-credential` mode: the caller's own credential for the backend
  service. The server keeps no credential of its own.
- `X-Mcp-User`: the user name set by your reverse proxy. Used for logs only, never for access
  decisions.

`GET /healthz` returns `ok` without auth.

## Add a server

1. Copy `servers/runbook-mcp` to `servers/<name>-mcp` and add it to `members` in `Cargo.toml`.
2. `src/domain/`: models, errors and ports (traits) for your domain. No I/O here.
3. `src/infra/`: adapters that implement the ports. Run the contract tests against a fake first.
4. `src/mcp/tools.rs`: a `#[tool_router]`; wrap each tool body in `rmcp_kit::telemetry::call`
   (or take `caller_from(&ctx)` and end with `rmcp_kit::telemetry::finish`).
5. `src/main.rs`: only `rmcp_kit::run::main(|| { /* build adapters */ Ok(move || XMcp::new(..)) }).await`.
6. Tests: `rmcp_kit::testing::{client, call_tool, assert_tools}` for the protocol, `http_call`
   for end to end, `assert_layering` for the domain layer.

## Docker

One `Dockerfile` builds any server in the workspace as a static musl binary on distroless:

```sh
docker build --build-arg SERVER=runbook-mcp -t runbook-mcp .
```

## Code style

Lints are strict (see `[workspace.lints]` in `Cargo.toml` and `clippy.toml`): no `unwrap` outside
tests, no `else` after `return`, and no `else if` (use `match` or an early return). Enable the
pre-commit hook once per clone:

```sh
git config core.hooksPath .githooks
```

## License

Licensed under either of [Apache License 2.0](LICENSE-APACHE) or [MIT](LICENSE-MIT) at your
option.
