//! `telemetry::finish` -> `observe::record` -> sink file: mot tool call = mot dong JSONL kem RequestMeta.
//! Binary rieng vi sink cai vao OnceLock toan cuc.

use std::sync::Arc;
use std::time::Duration;

use rmcp_kit::auth::Caller;
use rmcp_kit::observe::RequestMeta;
use rmcp_kit::observe::file::{self, Config, Sink};
use serde_json::Value;

struct Boom;
impl rmcp_kit::ToolFailure for Boom {
    fn code(&self) -> &'static str {
        "invalid_input"
    }
    fn message(&self) -> String {
        "bad".to_owned()
    }
}

fn lines(path: &std::path::Path) -> Vec<Value> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.is_empty())
        .map(|l| serde_json::from_str(l).expect("moi dong phai la JSON hop le"))
        .collect()
}

#[test]
fn finish_writes_one_line_per_call_with_meta() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("s1.jsonl");
    file::install(Sink::start(Config {
        dir: dir.path().to_owned(),
        server: "s1".to_owned(),
        flush_every: Duration::from_millis(10),
        ..Config::default()
    }));
    assert!(file::enabled());

    let meta = RequestMeta {
        request_id: "abcdef0123456789".to_owned(),
        arg_hash: "0123456789ab".to_owned(),
        arg_bytes: 7,
        client: "claude-code/2.1.0".to_owned(),
        input: None,
    };
    let caller = Caller(Some("u1".to_owned()), Some(Arc::new(meta)));
    let started = std::time::Instant::now();
    let ok = rmcp_kit::telemetry::finish::<_, Boom>("t_ok", &caller, started, "d", Ok(1));
    let err = rmcp_kit::telemetry::finish::<i32, Boom>("t_err", &caller, started, "d", Err(Boom));
    assert!(ok.is_ok() && err.is_ok());

    let mut rows = Vec::new();
    for _ in 0..300 {
        rows = lines(&path);
        if rows.len() >= 2 {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(rows.len(), 2, "{rows:?}");
    let by_tool = |n: &str| {
        rows.iter()
            .find(|r| r["tool"] == n)
            .cloned()
            .unwrap_or_else(|| panic!("thieu dong cho {n}"))
    };
    let (ok, err) = (by_tool("t_ok"), by_tool("t_err"));
    assert_eq!(ok["outcome"], "ok");
    assert_eq!(ok["user"], "u1");
    assert_eq!(ok["arg_hash"], "0123456789ab");
    assert_eq!(ok["request_id"], "abcdef0123456789");
    assert_eq!(ok["client"], "claude-code/2.1.0");
    assert!(ok["result_bytes"].as_u64().unwrap_or(0) > 0);
    assert_eq!(err["outcome"], "invalid_input");
    assert!(ok.get("input").is_none());
}
