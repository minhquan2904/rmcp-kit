//! Fake Jira server cho test adapter HTTP (axum trên 127.0.0.1:0).
use std::io::Write;
use std::sync::{Arc, LazyLock, Mutex};

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};

#[derive(Clone, Debug)]
pub struct Recorded {
    pub method: Method,
    pub uri: String,
    pub authorization: Option<String>,
    pub body: Option<serde_json::Value>,
}

#[derive(Clone, Default)]
pub struct Recorder {
    inner: Arc<Mutex<Vec<Recorded>>>,
}

impl Recorder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&self, request: Recorded) {
        self.inner
            .lock()
            .expect("recorder mutex poisoned")
            .push(request);
    }

    pub fn requests(&self) -> Vec<Recorded> {
        self.inner.lock().expect("recorder mutex poisoned").clone()
    }

    pub fn len(&self) -> usize {
        self.inner.lock().expect("recorder mutex poisoned").len()
    }
}

/// Ghi lại method/URI/Authorization/JSON body (body có thể rỗng).
pub async fn capture(
    recorder: &Recorder,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Body,
) -> Recorded {
    let authorization = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let bytes = axum::body::to_bytes(body, 1024 * 1024)
        .await
        .expect("read request body");
    let body = match bytes.is_empty() {
        true => None,
        false => serde_json::from_slice(&bytes).ok(),
    };
    let request = Recorded {
        method,
        uri: uri.to_string(),
        authorization,
        body,
    };
    recorder.push(request.clone());
    request
}

/// Buffer log dùng chung cho cả test binary.
#[derive(Clone, Default)]
pub struct LogBuffer(Arc<Mutex<Vec<u8>>>);

impl LogBuffer {
    pub fn clear(&self) {
        self.0.lock().expect("log buffer").clear();
    }

    pub fn text(&self) -> String {
        let bytes = self.0.lock().expect("log buffer").clone();
        String::from_utf8(bytes).expect("utf8 logs")
    }
}

impl Write for LogBuffer {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0.lock().expect("log buffer").extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for LogBuffer {
    type Writer = Self;

    fn make_writer(&'a self) -> Self {
        self.clone()
    }
}

/// Subscriber TRACE toàn cục, cài trước lời gọi Jira đầu tiên để interest cache đúng.
pub fn logs() -> &'static LogBuffer {
    static LOGS: LazyLock<LogBuffer> = LazyLock::new(|| {
        let buffer = LogBuffer::default();
        let subscriber = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::TRACE)
            .with_ansi(false)
            .with_writer(buffer.clone())
            .finish();
        tracing::subscriber::set_global_default(subscriber).expect("install test subscriber");
        buffer
    });
    &LOGS
}

/// Bind 127.0.0.1:0, serve tới hết test, trả base `/integrations/jira`.
pub async fn start(app: Router) -> String {
    let _ = logs();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind fake jira");
    let addr = listener.local_addr().expect("local addr");
    tokio::spawn(async move {
        axum::serve(listener, app).await.ok();
    });
    format!("http://{addr}/integrations/jira")
}

pub fn url(base: &str) -> reqwest::Url {
    reqwest::Url::parse(base).expect("valid base url")
}

/// `(status, body)` trả về nhanh cho handler.
pub fn reply(status: StatusCode, body: &'static str) -> Response {
    (status, body).into_response()
}

/// Tìm query pair trong URI đã ghi.
pub fn query_value(uri: &str, name: &str) -> Option<String> {
    let parsed = reqwest::Url::parse(&format!("http://x{uri}")).expect("recorded uri");
    parsed
        .query_pairs()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.into_owned())
}
