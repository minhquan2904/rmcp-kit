# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/).

## [1.0.1] - 2026-12-17

### Changed

- Clearer generic parameter names on `telemetry::call`; no behaviour change.

## [1.0.0] - 2026-12-17

First public release.

### Added

- `rmcp-kit` crate on `rmcp` 3.11:
  - `run::main`: one entry point for streamable HTTP, stdio (`--stdio`) and `healthcheck`.
  - Auth: bearer token from a file (constant-time compare) or per-user credential header
    (`X-Mcp-User-Credential`); `X-Mcp-User` for logs.
  - Stateless HTTP, `Host` allowlist, concurrency limit, 1 MiB body limit, `GET /healthz`.
  - Telemetry: one log line per tool call (`telemetry::call` / `finish`) and an optional JSONL
    event file with request id, argument hash and redacted input.
  - `ToolFailure` / `InputError` for structured tool errors (`code`, `message`, `retryable`, `next`).
  - Feature `testing`: in-process client, `call_tool`, `assert_tools`, `http_call`, `assert_layering`.
  - `examples/hello.rs`.
- `runbook-mcp` example: Markdown runbooks (`list_runbooks`, `get_runbook`, `search_runbooks`)
  and MCP skills served with `rmcp` `skills-fs` (`with_skills`).
- `jira-mcp` example: Jira Server / Data Center REST v2 tools with per-user PAT, optional
  read-only mode and egress proxy; benchmark script against `mcp-atlassian`.
- One Dockerfile for any server (static musl binary on distroless).
- Dual license: MIT OR Apache-2.0.

[1.0.1]: https://github.com/minhquan2904/rmcp-kit/compare/v1.0.0...v1.0.1
[1.0.0]: https://github.com/minhquan2904/rmcp-kit/releases/tag/v1.0.0
