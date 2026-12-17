use crate::observe::RequestMeta;
use crate::secret::Secret;
use std::sync::Arc;

/// User do reverse proxy gắn (header X-Mcp-User) va `RequestMeta` cua layer `observe::meta`
/// (chi co khi request la `tools/call`). CHỈ để ghi log/metrics.
/// CẤM dùng để quyết định quyền (OWASP A04).
#[derive(Clone, Debug, Default)]
pub struct Caller(pub Option<String>, pub Option<Arc<RequestMeta>>);

/// axum middleware: `Authorization` phải đúng `"Bearer <token>"`,
/// so sánh bằng `subtle::ConstantTimeEq`. Sai/thiếu → 401 body rỗng,
/// KHÔNG log giá trị header. Đúng → chen `Caller` vào request extensions.
fn unauth_response() -> axum::response::Response {
    let mut res = axum::response::Response::new(axum::body::Body::empty());
    *res.status_mut() = axum::http::StatusCode::UNAUTHORIZED;
    res
}

pub async fn require_bearer(
    axum::extract::State(token): axum::extract::State<std::sync::Arc<Secret>>,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use subtle::ConstantTimeEq;

    let expected = format!("Bearer {}", token.expose());
    let provided = req
        .headers()
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .map(std::string::ToString::to_string);

    let ok = match provided {
        Some(p) if p.len() == expected.len() => p.as_bytes().ct_eq(expected.as_bytes()).into(),
        _ => false,
    };

    if !ok {
        return unauth_response();
    }

    let caller = caller_of(&req);
    let mut req = req;
    req.extensions_mut().insert(caller);
    next.run(req).await
}

/// Header mang credential của chính user (BYO-cred, vd PAT của dịch vụ phía sau). Reverse proxy chuyển nguyên header này.
pub const USER_CREDENTIAL_HEADER: &str = "x-mcp-user-credential";

/// Credential của user gọi request hiện tại. `Debug` che giá trị, không có `Display`/`Serialize`.
/// Phải `Clone` vì `http::Extensions::insert` đòi `Clone`.
#[derive(Clone)]
pub struct UserCredential(std::sync::Arc<str>);

impl UserCredential {
    /// Giá trị thô. CHỈ để gắn vào request gửi upstream, không log.
    pub fn expose(&self) -> &str {
        &self.0
    }

    #[cfg(any(test, feature = "testing"))]
    pub fn for_test(s: &str) -> Self {
        Self(s.into())
    }
}

impl std::fmt::Debug for UserCredential {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "UserCredential(***)")
    }
}

/// 16..=512 ký tự ASCII in được, không khoảng trắng.
fn valid_credential(v: &str) -> bool {
    (16..=512).contains(&v.len()) && v.bytes().all(|b| (0x21..=0x7e).contains(&b))
}

fn caller_of(req: &axum::extract::Request) -> Caller {
    Caller(
        req.headers()
            .get("x-mcp-user")
            .and_then(|v| v.to_str().ok())
            .map(std::string::ToString::to_string),
        None,
    )
}

/// axum middleware cho `MCP_AUTH_MODE=user-credential`: header `X-Mcp-User-Credential` thiếu/sai dạng
/// → 401 body rỗng, KHÔNG log giá trị. Hợp lệ → chèn `UserCredential` và `Caller` vào extensions.
pub async fn require_user_credential(
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let cred = req
        .headers()
        .get(USER_CREDENTIAL_HEADER)
        .and_then(|v| v.to_str().ok())
        .filter(|v| valid_credential(v))
        .map(|v| UserCredential(v.into()));
    let Some(cred) = cred else {
        return unauth_response();
    };
    let caller = caller_of(&req);
    let mut req = req;
    req.extensions_mut().insert(cred);
    req.extensions_mut().insert(caller);
    next.run(req).await
}

/// Credential của tool call hiện tại (cùng đường với `caller_from`). stdio / bearer mode → None.
pub fn user_credential_from(
    ctx: &rmcp::service::RequestContext<rmcp::RoleServer>,
) -> Option<UserCredential> {
    ctx.extensions
        .get::<axum::http::request::Parts>()
        .and_then(|p| p.extensions.get::<UserCredential>())
        .cloned()
}

/// Caller cua tool call hien tai: `require_bearer` chen vao extensions cua request HTTP,
/// rmcp chuyen `http::request::Parts` vao `RequestContext.extensions`.
/// Layer `observe::meta` (chay sau auth) chen `RequestMeta` cung vao Parts do.
/// stdio khong co request HTTP -> `Caller::default()`.
pub fn caller_from(ctx: &rmcp::service::RequestContext<rmcp::RoleServer>) -> Caller {
    let Some(parts) = ctx.extensions.get::<axum::http::request::Parts>() else {
        return Caller::default();
    };
    let mut caller = parts
        .extensions
        .get::<Caller>()
        .cloned()
        .unwrap_or_default();
    caller.1 = parts.extensions.get::<RequestMeta>().cloned().map(Arc::new);
    caller
}

#[cfg(test)]
mod tests {
    use super::require_bearer;
    use crate::auth::Caller;
    use crate::secret::Secret;
    use axum::body::Body;
    use std::sync::Arc;
    use tower::ServiceExt;

    fn token() -> Arc<Secret> {
        let dir = tempfile::tempdir().expect("test setup");
        let path = dir.path().join("tok");
        std::fs::write(&path, "s3cret\n").expect("test setup");
        let s = Secret::from_file(&path).expect("test setup");
        let arc = Arc::new(s);
        std::mem::forget(dir);
        arc
    }

    async fn call(t: Arc<Secret>, headers: &[(&str, &str)]) -> axum::response::Response {
        let handler = |req: axum::extract::Request| async move {
            let caller = req
                .extensions()
                .get::<Caller>()
                .cloned()
                .unwrap_or_default();
            Ok::<_, axum::body::Bytes>((
                axum::http::StatusCode::OK,
                serde_json::to_string(&serde_json::json!({ "user": caller.0 }))
                    .expect("test setup"),
            ))
        };
        let app = axum::Router::new()
            .route("/x", axum::routing::get(handler))
            .layer(axum::middleware::from_fn_with_state(t, require_bearer));
        let mut req = axum::http::Request::builder().uri("/x");
        for (name, value) in headers {
            req = req.header(*name, *value);
        }
        app.oneshot(req.body(Body::empty()).expect("test setup"))
            .await
            .expect("test setup")
    }

    #[tokio::test]
    async fn missing_header_is_401() {
        let t = token();
        let resp = call(t, &[]).await;
        assert_eq!(resp.status(), axum::http::StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn wrong_bearer_is_401() {
        let t = token();
        let resp = call(t, &[("authorization", "Bearer wrong")]).await;
        assert_eq!(resp.status(), axum::http::StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn basic_scheme_is_401() {
        let t = token();
        let resp = call(t, &[("authorization", "Basic s3cret")]).await;
        assert_eq!(resp.status(), axum::http::StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn correct_bearer_is_200() {
        let t = token();
        let resp = call(t, &[("authorization", "Bearer s3cret")]).await;
        assert_eq!(resp.status(), axum::http::StatusCode::OK);
    }

    #[tokio::test]
    async fn user_header_is_passed_to_handler() {
        let t = token();
        let resp = call(
            t,
            &[("authorization", "Bearer s3cret"), ("x-mcp-user", "an")],
        )
        .await;
        let body = axum::body::to_bytes(resp.into_body(), 1024)
            .await
            .expect("test setup");
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&body)
                .expect("test setup")
                .get("user"),
            Some(&serde_json::json!("an"))
        );
    }

    #[tokio::test]
    async fn missing_user_header_is_none() {
        let t = token();
        let resp = call(t, &[("authorization", "Bearer s3cret")]).await;
        let body = axum::body::to_bytes(resp.into_body(), 1024)
            .await
            .expect("test setup");
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&body)
                .expect("test setup")
                .get("user"),
            Some(&serde_json::json!(null))
        );
    }

    mod user_credential {
        use crate::auth::{UserCredential, require_user_credential};
        use axum::body::Body;
        use tower::ServiceExt;

        const PAT: &str = "AbCdEfGhIjKlMnOpQrSt0123";

        async fn call(headers: &[(&str, &str)]) -> (axum::http::StatusCode, serde_json::Value) {
            let handler = |req: axum::extract::Request| async move {
                let cred = req
                    .extensions()
                    .get::<UserCredential>()
                    .map(|c| c.expose().to_string());
                let user = req
                    .extensions()
                    .get::<crate::auth::Caller>()
                    .and_then(|c| c.0.clone());
                serde_json::json!({ "cred": cred, "user": user }).to_string()
            };
            let app = axum::Router::new()
                .route("/x", axum::routing::get(handler))
                .layer(axum::middleware::from_fn(require_user_credential));
            let mut req = axum::http::Request::builder().uri("/x");
            for (n, v) in headers {
                req = req.header(*n, *v);
            }
            let resp = app
                .oneshot(req.body(Body::empty()).expect("test setup"))
                .await
                .expect("test setup");
            let status = resp.status();
            let body = axum::body::to_bytes(resp.into_body(), 4096)
                .await
                .expect("test setup");
            let json = serde_json::from_slice(&body).unwrap_or(serde_json::Value::Null);
            (status, json)
        }

        #[tokio::test]
        async fn missing_is_401() {
            assert_eq!(call(&[]).await.0, axum::http::StatusCode::UNAUTHORIZED);
        }

        #[tokio::test]
        async fn too_short_or_spaces_is_401() {
            let long = "x".repeat(513);
            let bad = ["short", "has space in the credential value", long.as_str()];
            let statuses = futures_statuses(&bad).await;
            assert!(
                statuses
                    .iter()
                    .all(|s| *s == axum::http::StatusCode::UNAUTHORIZED),
                "{statuses:?}"
            );
        }

        async fn futures_statuses(values: &[&str]) -> Vec<axum::http::StatusCode> {
            let mut out = Vec::new();
            for v in values {
                out.push(call(&[("x-mcp-user-credential", v)]).await.0);
            }
            out
        }

        #[tokio::test]
        async fn bearer_header_alone_is_401() {
            let auth = format!("Bearer {PAT}");
            let (st, _) = call(&[("authorization", auth.as_str())]).await;
            assert_eq!(st, axum::http::StatusCode::UNAUTHORIZED);
        }

        #[tokio::test]
        async fn valid_passes_credential_and_caller() {
            let (st, body) = call(&[("x-mcp-user-credential", PAT), ("x-mcp-user", "an")]).await;
            assert_eq!(st, axum::http::StatusCode::OK);
            assert_eq!(body["cred"], serde_json::json!(PAT));
            assert_eq!(body["user"], serde_json::json!("an"));
        }

        #[test]
        fn debug_is_redacted() {
            let d = format!("{:?}", UserCredential::for_test(PAT));
            assert!(!d.contains(PAT), "{d}");
        }
    }
}
