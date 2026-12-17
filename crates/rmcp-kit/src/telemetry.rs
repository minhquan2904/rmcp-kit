use crate::auth::Caller;

/// tracing JSON ra stderr (stdout la kenh MCP o che do --stdio!). Filter tu env LOG, mac dinh "info".
/// Goi lan hai -> bo qua (try_init), KHONG panic.
pub fn init() {
    let filter = tracing_subscriber::EnvFilter::try_from_env("LOG")
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt()
        .json()
        .with_writer(std::io::stderr)
        .with_env_filter(filter)
        .try_init();
}

/// Một event `tool_call` mức INFO, field: tool, user, ms, outcome, detail.
pub fn log_call(
    tool: &str,
    caller: &Caller,
    started: std::time::Instant,
    outcome: &str,
    detail: &str,
) {
    let ms = started.elapsed().as_millis();
    tracing::info!(
        target: "tool_call",
        tool = %tool,
        user = %caller.0.as_deref().unwrap_or(""),
        ms = %ms,
        outcome = %outcome,
        detail = %detail,
        "tool_call"
    );
}

/// Ket thuc mot tool call: dung MOT log_call (outcome "ok" | e.code()), roi Ok(v) -> tool_ok(v), Err(e) -> Ok(tool_error(&e)).
pub fn finish<T: serde::Serialize, E: crate::ToolFailure>(
    tool: &str,
    caller: &Caller,
    started: std::time::Instant,
    detail: &str,
    result: Result<T, E>,
) -> Result<rmcp::model::CallToolResult, rmcp::ErrorData> {
    let ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    let (outcome, res) = match result.map(crate::tool_ok) {
        Ok(Ok(res)) => ("ok", res),
        Ok(Err(e)) => {
            log_call(tool, caller, started, "serialize_error", detail);
            return Err(e);
        }
        Err(e) => (e.code(), crate::tool_error(&e)),
    };
    log_call(tool, caller, started, outcome, detail);
    crate::observe::record(tool, caller, ms, outcome, detail, &res);
    Ok(res)
}

/// Generic skeleton for a tool handler: pre (start timer, resolve caller from ctx) ->
/// execute (await `work`) -> post (`finish`: log + observe + map serialization errors).
/// Use as `call("tool_name", &ctx, &detail, async { ... }).await`.
/// Parameters: Q = tool name, U = unit of work (future), A = answer payload, N = non-success (error).
pub async fn call<Q, U, A, N>(
    tool: &Q,
    ctx: &rmcp::service::RequestContext<rmcp::RoleServer>,
    detail: &str,
    work: U,
) -> Result<rmcp::model::CallToolResult, rmcp::ErrorData>
where
    Q: AsRef<str> + ?Sized,
    U: Future<Output = Result<A, N>>,
    A: serde::Serialize,
    N: crate::ToolFailure,
{
    let started = std::time::Instant::now();
    let caller = crate::auth::caller_from(ctx);
    let r = work.await;
    finish(tool.as_ref(), &caller, started, detail, r)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct Buf(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for Buf {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn log_call_writes_json_fields() {
        let buf = Buf::default();
        let w = buf.clone();
        // Subscriber cuc bo cho thread nay: khong cai global, khong dinh event cua test khac.
        let sub = tracing_subscriber::fmt()
            .json()
            .with_writer(move || w.clone())
            .with_max_level(tracing::Level::INFO)
            .finish();
        tracing::subscriber::with_default(sub, || {
            log_call(
                "t",
                &Caller(Some("u".to_string()), None),
                std::time::Instant::now(),
                "ok",
                "id=a.md",
            );
        });

        let content = String::from_utf8_lossy(
            &buf.0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        )
        .into_owned();
        for f in [r#""tool":"t""#, r#""user":"u""#, r#""outcome":"ok""#] {
            assert!(content.contains(f), "thieu {f}: {content}");
        }
    }

    struct Boom;
    impl crate::ToolFailure for Boom {
        fn code(&self) -> &'static str {
            "boom"
        }
        fn message(&self) -> String {
            "boom message".to_string()
        }
    }

    #[test]
    fn finish_ok_and_err_map_to_tool_result() {
        let started = std::time::Instant::now();
        let caller = Caller(Some("u".to_string()), None);

        let ok_res = finish::<serde_json::Value, Boom>(
            "t",
            &caller,
            started,
            "d",
            Ok(serde_json::json!({"a": 1})),
        )
        .expect("finish Ok must succeed");
        assert_eq!(ok_res.is_error, Some(false));

        let err_res = finish::<serde_json::Value, Boom>("t", &caller, started, "d", Err(Boom))
            .expect("finish Err must succeed");
        assert_eq!(err_res.is_error, Some(true));
        let sc = err_res
            .structured_content
            .as_ref()
            .expect("structured_content must be set");
        assert_eq!(sc["code"], "boom");
    }
}
