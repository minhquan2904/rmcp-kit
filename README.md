# rmcp-kit

**Production-ready building blocks for MCP servers in Rust.**

[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](#license)
[![Rust 1.96+](https://img.shields.io/badge/rust-1.96%2B-orange.svg)](rust-toolchain.toml)
[![MCP](https://img.shields.io/badge/MCP-streamable%20HTTP%20%7C%20stdio-6e56cf.svg)](https://modelcontextprotocol.io)
[![rmcp 3.11](https://img.shields.io/badge/rmcp-3.11-informational.svg)](https://crates.io/crates/rmcp)

`rmcp-kit` sits on top of the official Rust SDK [`rmcp`](https://crates.io/crates/rmcp) and
handles everything a real MCP server repeats: transport, auth, limits, telemetry, error shape
and tests. Your server writes its tools; the kit does the rest.

- [Highlights](#highlights)
- [Quick start](#quick-start)
- [Skills over MCP (`skills-fs`)](#skills-over-mcp-skills-fs)
- [Example servers](#example-servers)
- [Configuration](#configuration)
- [Benchmarks](#benchmarks)
- [Project layout](#project-layout)
- [Changelog](CHANGELOG.md) · [Contributing](#contributing) · [Security](#security) · [License](#license)

## Highlights

- 🧠 **Skills over MCP**: ship `SKILL.md` playbooks next to your tools and serve them with
  `skills/list`, `skills/get` and `skill://` resources (rmcp `skills-fs`). The model learns *how*
  to use your tools from the server itself. [Details](#skills-over-mcp-skills-fs).
- 🚀 **One entry point**: `rmcp_kit::run::main` runs streamable HTTP (default), stdio
  (`--stdio`) or a container `healthcheck`, with graceful shutdown.
- 🔐 **Auth built in**: bearer token from a file (constant-time compare), or bring-your-own
  credential per user (`X-Mcp-User-Credential`), so the server stores no secret at all.
- 🛡️ **Safe defaults**: stateless HTTP (no session growth), `Host` allowlist, concurrency
  limit, 1 MiB body limit, `unsafe_code = "forbid"`.
- 📈 **Telemetry**: one structured log line per tool call (tool, user, outcome, ms) and an
  optional JSONL event file with request id, argument hash and client; secret-looking
  arguments are redacted.
- 🧾 **Stable errors**: `ToolFailure` gives every tool error a `code`, `message`, `retryable`
  and `next` hint the model can act on.
- 🧪 **Test kit** (feature `testing`): in-process MCP client, `call_tool`, `assert_tools`,
  `http_call`, and `assert_layering` to keep your domain free of I/O imports.
- 🐳 **One Dockerfile**: static musl binary on distroless, for any server in the workspace.

## Quick start

Requires Rust 1.96 (pinned in [`rust-toolchain.toml`](rust-toolchain.toml)).

A complete server with one tool ([`crates/rmcp-kit/examples/hello.rs`](crates/rmcp-kit/examples/hello.rs)):

```rust
use rmcp::handler::server::{router::tool::ToolRouter, wrapper::Parameters};
use rmcp::model::{CallToolResult, Implementation, ServerCapabilities, ServerConfig};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler, schemars, tool, tool_handler, tool_router};
use rmcp_kit::ToolFailure;

#[derive(serde::Deserialize, schemars::JsonSchema)]
struct GreetParams {
    /// Who to greet.
    name: String,
}

/// Domain error: a stable `code` the model can rely on, plus a human message.
struct EmptyName;

impl ToolFailure for EmptyName {
    fn code(&self) -> &'static str { "empty_name" }
    fn message(&self) -> String { "name must not be empty".into() }
}

#[derive(Clone)]
struct Hello {
    tool_router: ToolRouter<Self>,
}

#[tool_router]
impl Hello {
    fn new() -> Self {
        Self { tool_router: Self::tool_router() }
    }

    #[tool(description = "Say hello to someone.")]
    async fn greet(
        &self,
        Parameters(p): Parameters<GreetParams>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        // Measures the call, logs it with the caller, maps `EmptyName` to a tool error.
        rmcp_kit::telemetry::call("greet", &ctx, "", async {
            if p.name.trim().is_empty() {
                return Err(EmptyName);
            }
            Ok(serde_json::json!({ "greeting": format!("Hello, {}!", p.name) }))
        })
        .await
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for Hello {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("hello", env!("CARGO_PKG_VERSION")))
    }
}

#[tokio::main]
async fn main() -> std::process::ExitCode {
    rmcp_kit::run::main(|| Ok(Hello::new)).await
}
```

Run it:

```sh
# stdio (local MCP clients)
cargo run -p rmcp-kit --example hello -- --stdio

# streamable HTTP on 127.0.0.1:8000 with a bearer token
printf '%s' "$(openssl rand -hex 32)" > /tmp/mcp-token
MCP_TOKEN_FILE=/tmp/mcp-token MCP_ALLOWED_HOSTS=localhost,127.0.0.1 MCP_BIND=127.0.0.1:8000 \
  cargo run -p rmcp-kit --example hello
```

An invalid call comes back as a structured tool error the model can act on:

```json
{"code": "empty_name", "message": "name must not be empty", "retryable": false, "next": null}
```

## Skills over MCP (`skills-fs`)

Tool descriptions say *what* a tool does. A **skill** says *how to use the tools well*: which to
call first, how to narrow a query, what not to do. With `rmcp`'s `skills-fs` feature a server
serves skills straight from a folder, and any MCP client can discover and read them.

**1. Write the skill** — one folder per skill, a `SKILL.md` with YAML front matter
([`servers/runbook-mcp/skills/runbooks/SKILL.md`](servers/runbook-mcp/skills/runbooks/SKILL.md)):

```text
servers/runbook-mcp/skills/
└── runbooks/
    └── SKILL.md      # ---\nname: runbooks\ndescription: ...\n---\n# Using runbooks ...
```

**2. Load and serve it** — enable the feature and attach the catalog:

```toml
rmcp = { version = "=3.11.0", features = ["skills-fs"] }
```

```rust
use rmcp::handler::server::skill_catalog::SkillCatalog;

rmcp_kit::run::main(|| {
    let store = Arc::new(FsStore::from_env()?);
    let skills = Arc::new(SkillCatalog::from_dir(std::env::var("SKILLS_DIR")?)?);
    Ok(move || RunbookMcp::new(store.clone()).with_skills(skills.clone()))
})
.await
```

The server then advertises the `skills` and `resources` capabilities and answers
`skills/list`, `skills/get`, `resources/list`, `resources/read` and directory reads. See the
`ServerHandler` impl in [`servers/runbook-mcp/src/mcp/tools.rs`](servers/runbook-mcp/src/mcp/tools.rs)
for the five small handlers.

**3. Point the model to it** — mention the URI in the server instructions, e.g.
`Read the skill skill://runbooks/SKILL.md before the first call.`

Try it:

```sh
RUNBOOK_ROOT=servers/runbook-mcp/example-runbooks SKILLS_DIR=servers/runbook-mcp/skills \
  cargo run -p runbook-mcp -- --stdio
# then send: {"jsonrpc":"2.0","id":2,"method":"skills/list","params":{}}
```

Tips:

- Keep skills in the image (the Dockerfile copies `servers/<name>/skills` to `/app/skills`)
  rather than mounting a host folder: they are content the model trusts, so review them like code.
- Test them like tools: [`servers/runbook-mcp/tests/skills.rs`](servers/runbook-mcp/tests/skills.rs)
  checks that the skill is listed, readable and referenced from the instructions.

## Example servers

### `runbook-mcp`

Serves Markdown runbooks from a folder, plus the `runbooks` skill. Read only.

| Tool | Purpose |
|---|---|
| `list_runbooks` | List runbooks (id, title, size); optional `filter` |
| `get_runbook` | Read one runbook, or one `section` by heading |
| `search_runbooks` | Case-insensitive line search with snippets |

Env: `RUNBOOK_ROOT` (folder of `.md` files, required), `SKILLS_DIR` (default `/app/skills`).
Files are only served if they were found by the directory walk; paths never leave `RUNBOOK_ROOT`.

### `jira-mcp`

Jira Server / Data Center (REST v2) for AI agents. Each request carries the caller's own
Personal Access Token in `X-Mcp-User-Credential`, so the server holds no Jira credential and
every action is done as the real user.

| Tool | Purpose |
|---|---|
| `jira_search` | JQL search |
| `jira_get_issue` | Read one issue (fields, comments, optional `expand`) |
| `jira_get_transitions` | Transitions available for an issue |
| `jira_get_user_profile` | A user's profile (`me` for the caller) |
| `jira_add_comment` | Comment in Jira wiki markup |
| `jira_add_worklog` | Log work |
| `jira_transition_issue` | Move an issue, with optional `fields` and comment |
| `jira_create_issue` | Create an issue |
| `jira_update_issue` | Update fields |

| Variable | Required | Meaning |
|---|---|---|
| `JIRA_BASE_URL` | yes | Base URL, `https` only, no credentials or query |
| `JIRA_ALLOWED_HOST` | no | If set, the host of `JIRA_BASE_URL` must match it |
| `JIRA_HTTPS_PROXY` | no | Egress proxy (`http://` or `https://`); the global `HTTPS_PROXY` is ignored |
| `JIRA_READ_ONLY` | no | `true` hides every write tool |

Run it with `MCP_AUTH_MODE=user-credential`.

## Configuration

Shared by every server built with the kit (HTTP mode):

| Variable | Default | Meaning |
|---|---|---|
| `MCP_AUTH_MODE` | `bearer` | `bearer` or `user-credential` |
| `MCP_TOKEN_FILE` | — | Token file, required in `bearer` mode |
| `MCP_ALLOWED_HOSTS` | — | Comma-separated `Host` values to accept, required |
| `MCP_BIND` | `0.0.0.0:8000` | Listen address |
| `MCP_MAX_INFLIGHT` | `16` | Concurrent requests |
| `MCP_EVENT_LOG_DIR` | — | Write one JSONL event per tool call here |
| `MCP_TRACE_INPUT_UNTIL` | — | RFC 3339 time; until then events include the redacted tool input |
| `LOG` | `info` | Log filter (`tracing-subscriber` syntax); logs go to stderr as JSON |

Headers:

- `Authorization: Bearer <token>` in `bearer` mode.
- `X-Mcp-User-Credential` in `user-credential` mode: the caller's credential for the backend.
- `X-Mcp-User`: user name set by your reverse proxy; for logs only, never for access decisions.

`GET /healthz` answers `ok` without auth. In a container, `/app/server healthcheck` calls it.

## Benchmarks

`jira-mcp` against the popular Python server
[`mcp-atlassian`](https://github.com/sooperset/mcp-atlassian) (Jira tools only), same user and
same self-hosted Jira Server, both over streamable HTTP on `127.0.0.1`, on a MacBook.
30 sequential calls, then 30 at concurrency 8.

| Metric | `jira-mcp` (Rust) | `mcp-atlassian` (Python) |
|---|---|---|
| Artifact | 11 MB static binary | `uvx` environment |
| Start → `/mcp` answers | ~0.6 s | ~3.0 s |
| Memory (RSS) idle / after load | **4 MB / 18 MB** | 179 MB / 202 MB |
| `jira_get_user_profile` p50 / p95 | **70 / 115 ms** | 435 / 639 ms |
| `jira_search` (10 issues) p50 / p95 | **85 / 167 ms** | 318 / 380 ms |
| Throughput at concurrency 8 (profile / search) | **49 / 41 req/s** | 11 / 16 req/s |
| Errors | 0 | 0 |

The Jira round trip is most of the Rust latency; the Python server adds about 250–350 ms of
its own per call. Absolute numbers depend on your network and Jira; the ratio is the point.
Reproduce with your own instance:

```sh
JIRA_URL=https://jira.example.com JIRA_PAT=... servers/jira-mcp/bench/bench-rs-vs-py.sh
```

## Project layout

```text
crates/rmcp-kit/          the kit: run, auth, config, observe, telemetry, error, testing
  examples/hello.rs       smallest complete server
servers/runbook-mcp/      example: files + skills (skills-fs)
servers/jira-mcp/         example: HTTP backend + per-user credentials
Dockerfile                builds any server: --build-arg SERVER=<name>
```

Each server follows the same layers: `domain/` (models, errors, ports; no I/O), `infra/`
(adapters), `mcp/` (params and tools), `main.rs` (composition only).

### Add your own server

1. Copy `servers/runbook-mcp` to `servers/<name>-mcp` and add it to `members` in `Cargo.toml`.
2. Write `src/domain/` and its contract tests against a fake.
3. Implement the ports in `src/infra/`.
4. Write tools in `src/mcp/tools.rs`, each wrapped in `rmcp_kit::telemetry::call`.
5. Keep `src/main.rs` to `rmcp_kit::run::main(|| { ... })`.
6. Optional: add `skills/<name>/SKILL.md` and `.with_skills(..)`.

```sh
docker build --build-arg SERVER=<name>-mcp -t <name>-mcp .
```

## Contributing

Issues and pull requests are welcome. Before you open a PR:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
git config core.hooksPath .githooks   # once per clone
```

Lints are strict on purpose (see `[workspace.lints]` in `Cargo.toml` and `clippy.toml`): no
`unwrap` outside tests, no `else` after `return`, no `else if` (use `match` or return early).

The MSRV is Rust 1.96. `rmcp` is pinned to an exact version because its API moves fast; upgrades
are deliberate.

## Security

Please report vulnerabilities privately through
[GitHub security advisories](https://github.com/minhquan2904/rmcp-kit/security/advisories/new),
not in public issues.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option. Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual licensed
as above, without any additional terms or conditions.
