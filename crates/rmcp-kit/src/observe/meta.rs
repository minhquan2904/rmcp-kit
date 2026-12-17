//! Tower layer tinh `RequestMeta` cho moi request `tools/call` tren /mcp.
//!
//! - Doc body dung MOT lan (toi da 1 MiB, vuot -> 413 body rong), parse JSON, tinh meta,
//!   roi tra body NGUYEN BAN cho rmcp (`Body::from(bytes)`) — response khong doi.
//! - Khong phai POST / khong phai JSON / khong phai `tools/call` -> khong gan meta.
//! - `input` chi co khi `MCP_TRACE_INPUT_UNTIL` (RFC3339) con hieu luc: che key bi mat, cat 4 KiB.

use crate::observe::RequestMeta;
use axum::body::{Body, Bytes};
use axum::extract::Request;
use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use time::OffsetDateTime;

/// Body toi da cua mot request /mcp; vuot -> 413 (rmcp cung khong can body lon hon).
pub const MAX_BODY_BYTES: usize = 1024 * 1024;
/// `input` toi da (byte JSON) truoc khi thay bang chuoi cat + "…".
const MAX_INPUT_BYTES: usize = 4096;
/// RFC3339; thieu/khong parse duoc/het han -> `input` = None. Doc moi request (env co the doi).
const TRACE_INPUT_ENV: &str = "MCP_TRACE_INPUT_UNTIL";
const REDACTED: &str = "***";
/// Key bi mat (khop substring, khong phan biet hoa thuong) -> che value.
// `pat` chi khop nguyen key hoac hau to `_pat` (tranh che nham `path`, `pattern`).
const SECRET_KEY: &str = "(?i)token|password|secret|credential|authorization|cookie|^pat$|_pat$";

static REQUEST_SEQ: AtomicU64 = AtomicU64::new(0);

/// axum middleware dat SAU auth (auth tu choi truoc; body cua request chua xac thuc khong bi doc).
pub async fn request_meta(req: Request, next: Next) -> Response {
    if req.method() != axum::http::Method::POST {
        return next.run(req).await;
    }
    let (mut parts, body) = req.into_parts();
    let bytes: Bytes = match axum::body::to_bytes(body, MAX_BODY_BYTES).await {
        Ok(b) => b,
        Err(_) => return StatusCode::PAYLOAD_TOO_LARGE.into_response(),
    };
    if let Some(mut meta) = meta_for(&bytes) {
        meta.client = client_of(&parts.headers);
        parts.extensions.insert(meta);
    }
    next.run(Request::from_parts(parts, Body::from(bytes)))
        .await
}

/// User-Agent da loc: chi ASCII in duoc (log/JSON an toan), toi da 80 ky tu; thieu -> "".
fn client_of(headers: &axum::http::HeaderMap) -> String {
    headers
        .get(axum::http::header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .chars()
        .filter(|c| (' '..='~').contains(c))
        .take(80)
        .collect()
}

/// `None` khi body khong phai JSON object/array hoac khong co `tools/call`.
fn meta_for(bytes: &[u8]) -> Option<RequestMeta> {
    let value: Value = serde_json::from_slice(bytes).ok()?;
    let arguments = tools_call_arguments(&value)?;
    let canonical = canonical_json(arguments);
    Some(RequestMeta {
        request_id: new_request_id(),
        arg_hash: sha256_hex(canonical.as_bytes()).chars().take(12).collect(),
        arg_bytes: canonical.len(),
        client: String::new(),
        input: debug_input(arguments),
    })
}

/// `None` = khong phai `tools/call`; `Some(None)` = `tools/call` thieu `params.arguments`.
/// Batch JSON-RPC (mang): lay phan tu `tools/call` dau tien.
fn tools_call_arguments(value: &Value) -> Option<Option<&Value>> {
    match value {
        Value::Array(items) => items.iter().find_map(tools_call_arguments_one),
        _ => tools_call_arguments_one(value),
    }
}

fn tools_call_arguments_one(value: &Value) -> Option<Option<&Value>> {
    let obj = value.as_object()?;
    match obj.get("method").and_then(Value::as_str) {
        Some("tools/call") => Some(obj.get("params").and_then(|p| p.get("arguments"))),
        _ => None,
    }
}

/// JSON chuan: key object sap xep de quy, khong khoang trang; arguments thieu -> "{}".
fn canonical_json(arguments: Option<&Value>) -> String {
    let Some(value) = arguments else {
        return "{}".to_string();
    };
    let mut out = String::new();
    canonical_into(value, &mut out);
    out
}

fn canonical_into(value: &Value, out: &mut String) {
    match value {
        Value::Object(map) => {
            out.push('{');
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort_unstable();
            for (i, key) in keys.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                push_json_string(key, out);
                out.push(':');
                canonical_into(&map[key], out);
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                canonical_into(item, out);
            }
            out.push(']');
        }
        Value::String(s) => push_json_string(s, out),
        Value::Number(n) => out.push_str(&n.to_string()),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Null => out.push_str("null"),
    }
}

fn push_json_string(s: &str, out: &mut String) {
    // Escape theo serde_json (vd `"` -> `\"`); `&str` luon serialize duoc.
    out.push_str(&serde_json::to_string(s).unwrap_or_default());
}

fn sha256_hex(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// 16 hex: sha256("{nanos}-{seq}") — duy nhat ke ca khi cung mot nanosecond.
fn new_request_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let seq = REQUEST_SEQ.fetch_add(1, Ordering::Relaxed);
    sha256_hex(format!("{nanos}-{seq}").as_bytes())
        .chars()
        .take(16)
        .collect()
}

fn debug_input(arguments: Option<&Value>) -> Option<Value> {
    debug_input_until(arguments, trace_input_until())
}

/// Tach khoi env de unit test khong phai `set_var` (edition 2024: `set_var` la `unsafe`).
fn debug_input_until(arguments: Option<&Value>, until: Option<OffsetDateTime>) -> Option<Value> {
    let until = until?;
    if OffsetDateTime::now_utc() >= until {
        return None;
    }
    let value = arguments
        .cloned()
        .unwrap_or_else(|| Value::Object(Map::new()));
    Some(truncate_input(redact(&value)))
}

fn trace_input_until() -> Option<OffsetDateTime> {
    let raw = std::env::var(TRACE_INPUT_ENV).ok()?;
    OffsetDateTime::parse(&raw, &time::format_description::well_known::Rfc3339).ok()
}

/// Che de quy moi value cua key khop `SECRET_KEY`.
fn redact(value: &Value) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, v)| (k.clone(), redact_entry(k, v)))
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(redact).collect()),
        other => other.clone(),
    }
}

fn redact_entry(key: &str, value: &Value) -> Value {
    if secret_key().is_match(key) {
        return Value::String(REDACTED.to_string());
    }
    redact(value)
}

fn secret_key() -> &'static regex::Regex {
    static RE: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(SECRET_KEY).expect("SECRET_KEY la regex hang so"));
    &RE
}

/// JSON > 4 KiB -> chuoi 4 KiB dau (cat o ranh gioi char) + "…".
fn truncate_input(value: Value) -> Value {
    let text = serde_json::to_string(&value).unwrap_or_default();
    if text.len() <= MAX_INPUT_BYTES {
        return value;
    }
    let mut end = MAX_INPUT_BYTES;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    Value::String(format!("{}…", &text[..end]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_json_sorts_keys_deeply() {
        let a: Value = serde_json::from_str(r#"{"b":1,"a":[{"d":1,"c":2}]}"#).unwrap();
        let b: Value = serde_json::from_str(r#"{"a":[{"c":2,"d":1}],"b":1}"#).unwrap();
        assert_eq!(canonical_json(Some(&a)), canonical_json(Some(&b)));
        assert_eq!(canonical_json(Some(&a)), r#"{"a":[{"c":2,"d":1}],"b":1}"#);
    }

    #[test]
    fn canonical_json_absent_arguments_is_empty_object() {
        assert_eq!(canonical_json(None), "{}");
    }

    #[test]
    fn meta_only_for_tools_call() {
        let call = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {"name": "t", "arguments": {"b": 1, "a": 2}}
        });
        let meta = meta_for(call.to_string().as_bytes()).expect("tools/call phai co meta");
        assert_eq!(meta.arg_bytes, r#"{"a":2,"b":1}"#.len());
        assert_eq!(meta.arg_hash.len(), 12);
        assert_eq!(meta.request_id.len(), 16);
        assert!(meta.arg_hash.bytes().all(|b| b.is_ascii_hexdigit()));
        assert!(meta.request_id.bytes().all(|b| b.is_ascii_hexdigit()));
        for method in ["tools/list", "initialize", "notifications/initialized"] {
            let body = serde_json::json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": method,
                "params": {}
            });
            assert!(
                meta_for(body.to_string().as_bytes()).is_none(),
                "{method} khong duoc co meta"
            );
        }
        assert!(meta_for(b"not json").is_none());
        assert!(meta_for(b"[]").is_none());
    }

    #[test]
    fn batch_uses_first_tools_call() {
        let body = serde_json::json!([
            {"jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {}},
            {"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "t", "arguments": {"a": 1}}}
        ]);
        let meta = meta_for(body.to_string().as_bytes()).expect("batch co tools/call");
        assert_eq!(meta.arg_bytes, r#"{"a":1}"#.len());
    }

    #[test]
    fn debug_input_redacts_nested_secret_keys() {
        let args = serde_json::json!({
            "token": "abc",
            "nested": {"password": "p", "X-Credential": "c", "ok": 1},
            "list": [{"secret": "s"}],
            "keep": "v"
        });
        let until = OffsetDateTime::now_utc() + time::Duration::hours(1);
        let input = debug_input_until(Some(&args), Some(until)).expect("debug dang bat");
        assert_eq!(input["token"], REDACTED);
        assert_eq!(input["nested"]["password"], REDACTED);
        assert_eq!(input["nested"]["X-Credential"], REDACTED);
        assert_eq!(input["list"][0]["secret"], REDACTED);
        assert_eq!(input["keep"], "v");
        assert_eq!(input["nested"]["ok"], 1);
    }

    #[test]
    fn debug_input_none_when_unset_or_expired() {
        let args = serde_json::json!({"a": 1});
        assert!(debug_input_until(Some(&args), None).is_none());
        let past = OffsetDateTime::now_utc() - time::Duration::hours(1);
        assert!(debug_input_until(Some(&args), Some(past)).is_none());
    }

    #[test]
    fn debug_input_truncates_over_4k_on_char_boundary() {
        let args = serde_json::json!({"a": "x".repeat(MAX_INPUT_BYTES + 100)});
        let until = OffsetDateTime::now_utc() + time::Duration::hours(1);
        let input = debug_input_until(Some(&args), Some(until)).expect("debug dang bat");
        let text = input.as_str().expect("qua dai -> bi cat thanh chuoi");
        assert!(text.ends_with('…'));
        assert!(text.len() <= MAX_INPUT_BYTES + '…'.len_utf8());
    }

    #[test]
    fn client_of_keeps_printable_ascii_max_80() {
        let mut h = axum::http::HeaderMap::new();
        assert_eq!(super::client_of(&h), "");
        h.insert(
            axum::http::header::USER_AGENT,
            "claude-code/2.1.0 (cli)".parse().expect("ua"),
        );
        assert_eq!(super::client_of(&h), "claude-code/2.1.0 (cli)");
        h.insert(
            axum::http::header::USER_AGENT,
            "x".repeat(200).parse().expect("ua"),
        );
        assert_eq!(super::client_of(&h).len(), 80);
    }
}
