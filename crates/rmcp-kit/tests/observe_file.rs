//! Test sink file: moi `Event` = mot dong JSONL, xoay vong theo `max_bytes`, `send` khong block.

use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

use rmcp_kit::observe::file::{self, Config, Sink};
use rmcp_kit::observe::{Event, RequestMeta};
use serde_json::Value;

const TIMESTAMP: &str = "2026-12-03T00:00:00Z";

fn event(tool: &str, request_id: &str, input: Option<Value>) -> Event {
    Event {
        server: "test-server".to_owned(),
        tool: tool.to_owned(),
        user: "alice".to_owned(),
        outcome: "ok".to_owned(),
        ms: 12,
        detail: "d".to_owned(),
        result_bytes: 3,
        timestamp: TIMESTAMP.to_owned(),
        meta: RequestMeta {
            request_id: request_id.to_owned(),
            arg_hash: "abcdef123456".to_owned(),
            arg_bytes: 17,
            client: String::new(),
            input,
        },
    }
}

fn cfg(dir: &Path, server: &str) -> Config {
    Config {
        dir: dir.to_owned(),
        server: server.to_owned(),
        flush_every: Duration::from_millis(10),
        ..Config::default()
    }
}

fn lines(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect()
}

fn parsed(lines: &[String]) -> Vec<Value> {
    lines
        .iter()
        .map(|l| serde_json::from_str(l).expect("moi dong phai la JSON hop le"))
        .collect()
}

fn wait_lines(path: &Path, n: usize) -> Vec<String> {
    for _ in 0..300 {
        let got = lines(path);
        if got.len() >= n {
            return got;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("file {} khong du {n} dong", path.display());
}

// 1. 3 event -> dung 3 dong JSON, field phang o top level, `input` vang mat khi None.
#[test]
fn writes_one_flat_json_line_per_event() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("srv.jsonl");
    let sink = Sink::start(cfg(dir.path(), "srv"));

    sink.send(event("read_file", "req-1", None));
    sink.send(event(
        "write_file",
        "req-2",
        Some(serde_json::json!({"a": 1})),
    ));
    sink.send(event("read_file", "req-3", None));

    let got = wait_lines(&path, 3);
    assert_eq!(got.len(), 3, "{got:?}");
    let rows = parsed(&got);
    assert_eq!(rows[0]["tool"], "read_file");
    assert_eq!(rows[0]["server"], "test-server");
    assert_eq!(rows[0]["request_id"], "req-1");
    assert_eq!(rows[0]["arg_hash"], "abcdef123456");
    assert_eq!(rows[0]["arg_bytes"], 17);
    assert_eq!(rows[0]["timestamp"], TIMESTAMP);
    assert!(rows[0].get("input").is_none(), "input phai vang mat");
    assert!(
        rows[0].get("meta").is_none(),
        "RequestMeta phai duoc flatten"
    );
    assert_eq!(rows[1]["input"], serde_json::json!({"a": 1}));
    assert!(rows[2].get("input").is_none());
}

// 2. max_bytes nho -> xoay vong: file + file.1, khong dong nao bi cat, event moi nhat o file.
#[test]
fn rotates_when_file_exceeds_max_bytes() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("rot.jsonl");
    let rotated = dir.path().join("rot.jsonl.1");
    let mut config = cfg(dir.path(), "rot");
    config.max_bytes = 300;
    let sink = Sink::start(config);

    for i in 0..10 {
        sink.send(event(&format!("tool-{i}"), &format!("req-{i}"), None));
    }

    let mut latest = Vec::new();
    for _ in 0..300 {
        let got = parsed(&lines(&path));
        if got
            .last()
            .and_then(|v| v.get("tool"))
            .and_then(Value::as_str)
            == Some("tool-9")
        {
            latest = got;
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        latest
            .last()
            .and_then(|v| v.get("tool"))
            .and_then(Value::as_str),
        Some("tool-9"),
        "event moi nhat phai o file hien tai"
    );
    assert!(
        rotated.is_file(),
        "phai co file xoay vong {}",
        rotated.display()
    );

    let current = parsed(&lines(&path));
    let previous = parsed(&lines(&rotated));
    assert!(!current.is_empty() && !previous.is_empty());
    assert!(
        current.len() + previous.len() <= 10,
        "current={} previous={}",
        current.len(),
        previous.len()
    );
    for row in current.iter().chain(previous.iter()) {
        assert!(row.get("tool").is_some(), "dong bi cat: {row}");
        assert!(row.get("timestamp").is_some(), "dong bi cat: {row}");
    }
}

// 3. Gui 10_000 event khong block; moi event hoac duoc ghi hoac bi dem vao dropped.
#[test]
fn send_is_non_blocking_and_accounts_for_every_event() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("fast.jsonl");
    let sink = Sink::start(cfg(dir.path(), "fast"));

    let started = Instant::now();
    for i in 0..10_000 {
        sink.send(event("tool", &format!("req-{i}"), None));
    }
    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_millis(200),
        "send blocked for {elapsed:?}"
    );

    let mut total = 0;
    for _ in 0..600 {
        total = usize::try_from(sink.dropped()).unwrap_or(0) + lines(&path).len();
        if total >= 10_000 {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(total, 10_000, "dropped={}", sink.dropped());
}

// 4. config: thieu MCP_EVENT_LOG_DIR -> None; ten server duoc sanitize.
#[test]
fn config_requires_dir_and_sanitizes_server_name() {
    assert!(file::config_from_vars(|_| None, "srv").is_none());

    let mut vars = HashMap::new();
    vars.insert("MCP_EVENT_LOG_DIR".to_owned(), " /var/log/mcp ".to_owned());
    let get = |key: &str| vars.get(key).cloned();

    let cfg = file::config_from_vars(get, "Demo MCP/x").expect("config khi co dir");
    assert_eq!(cfg.dir, std::path::PathBuf::from("/var/log/mcp"));
    assert_eq!(cfg.server, "demo-mcp-x");
    assert_eq!(cfg.max_bytes, 50 * 1024 * 1024);
    assert_eq!(cfg.queue, 1000);
    assert_eq!(cfg.flush_every, Duration::from_secs(1));

    assert_eq!(
        file::config_from_vars(get, "").map(|c| c.server),
        Some("unknown".to_owned())
    );
}
