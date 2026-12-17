//! Quan sat tool call tap trung.
//! - `meta`: tower layer tren /mcp tinh `RequestMeta` cho moi `tools/call`.
//! - `file`: ghi `Event` thanh mot dong JSONL theo server, khong bao gio chan tool call.

pub mod file;
pub mod meta;

/// Thong tin request do layer `meta` tinh, gan vao `http::request::Parts.extensions`.
/// `input` chi co khi che do debug (`MCP_TRACE_INPUT_UNTIL`) con hieu luc, da che + cat 4 KiB.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct RequestMeta {
    pub request_id: String,
    /// sha256 cua `params.arguments` dang chuan (key sap xep, khong khoang trang), 12 ky tu hex dau.
    pub arg_hash: String,
    pub arg_bytes: usize,
    /// Client goi (header User-Agent, vd `claude-code/2.1.0`, `mcp-remote/0.1`), cat 80 ky tu in duoc.
    pub client: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input: Option<serde_json::Value>,
}

/// Mot tool call da ket thuc = mot dong JSONL (schema v1, phang):
/// `{"server","tool","user","outcome","ms","detail","result_bytes","timestamp",
///   "request_id","arg_hash","arg_bytes","client","input"?}`.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Event {
    pub server: String,
    pub tool: String,
    pub user: String,
    /// "ok" hoac ma loi (`ToolFailure::code`).
    pub outcome: String,
    pub ms: u64,
    pub detail: String,
    pub result_bytes: usize,
    /// RFC3339 UTC luc ket thuc.
    pub timestamp: String,
    #[serde(flatten)]
    pub meta: RequestMeta,
}

static SERVER: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Goi mot lan luc khoi dong HTTP: ghi ten server (ten file JSONL) va bat sink neu du cau hinh.
pub fn init(server: &str) {
    let _ = SERVER.set(server.to_owned());
    file::init_from_env(server);
}

/// Gui mot `Event` cho tool call vua xong. No-op (khong tinh gi) khi exporter tat.
pub fn record(
    tool: &str,
    caller: &crate::auth::Caller,
    ms: u64,
    outcome: &str,
    detail: &str,
    result: &rmcp::model::CallToolResult,
) {
    if !file::enabled() {
        return;
    }
    let timestamp = time::OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default();
    file::emit(Event {
        server: SERVER.get().cloned().unwrap_or_default(),
        tool: tool.to_owned(),
        user: caller.0.clone().unwrap_or_default(),
        outcome: outcome.to_owned(),
        ms,
        detail: detail.to_owned(),
        result_bytes: serde_json::to_vec(result).map_or(0, |b| b.len()),
        timestamp,
        meta: caller.1.as_deref().cloned().unwrap_or_default(),
    });
}
