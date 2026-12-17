use crate::config::KitConfig;
use crate::health;
use rmcp::ServiceExt;
use rmcp::transport::streamable_http_server::{
    StreamableHttpServerConfig, StreamableHttpService, session::never::NeverSessionManager,
};
use std::sync::Arc;

/// Router http: GET /healthz -> 200 "ok" (không auth);
/// /mcp -> StreamableHttpService (stateless: legacy_session_mode=false, json_response=true,
///          allowed_hosts=cfg.allowed_hosts, cancellation token con)
///          bọc bởi require_bearer (hoặc require_user_credential theo cfg.auth) + tower::limit::ConcurrencyLimitLayer(cfg.max_inflight).
pub fn router<S, F>(
    cfg: &KitConfig,
    factory: F,
    ct: &tokio_util::sync::CancellationToken,
) -> axum::Router
where
    S: rmcp::ServerHandler,
    F: Fn() -> S + Send + Sync + Clone + 'static,
{
    let mcp_service = StreamableHttpService::new(
        move || Ok(factory()),
        Arc::new(NeverSessionManager::default()),
        StreamableHttpServerConfig::default()
            .with_legacy_session_mode(false)
            .with_json_response(true)
            .with_allowed_hosts(cfg.allowed_hosts.clone())
            .with_cancellation_token(ct.child_token()),
    );

    let mcp_route = axum::routing::post_service(mcp_service)
        // observe::meta chay SAU auth (layer them sau nam ngoai): body chua xac thuc khong bi parse.
        .layer(axum::middleware::from_fn(
            crate::observe::meta::request_meta,
        ));
    let mcp_route = match &cfg.auth {
        crate::config::Auth::Bearer(token) => mcp_route.layer::<_, std::convert::Infallible>(
            axum::middleware::from_fn_with_state(Arc::clone(token), crate::auth::require_bearer),
        ),
        crate::config::Auth::UserCredential => mcp_route.layer::<_, std::convert::Infallible>(
            axum::middleware::from_fn(crate::auth::require_user_credential),
        ),
    }
    .layer(tower::limit::ConcurrencyLimitLayer::new(cfg.max_inflight));

    axum::Router::new()
        .route("/healthz", axum::routing::get(|| async { "ok" }))
        .route("/mcp", mcp_route)
}

/// Chế độ chạy: Http, Stdio, hoặc Healthcheck.
pub enum Mode {
    Stdio,
    Http,
    Healthcheck,
}

/// argv[1]: "--stdio" -> Stdio, "healthcheck" -> Healthcheck, không có -> Http, khác -> Err.
pub fn mode_from_args(args: &[String]) -> anyhow::Result<Mode> {
    match args.get(1).map(std::string::String::as_str) {
        None => Ok(Mode::Http),
        Some("--stdio") => Ok(Mode::Stdio),
        Some("healthcheck") => Ok(Mode::Healthcheck),
        Some(other) => Err(anyhow::anyhow!("lệnh không rõ: {other}")),
    }
}

/// Http: bind cfg.bind, axum::serve + graceful shutdown khi SIGTERM hoặc ctrl_c -> ct.cancel().
/// Stdio: factory().serve(rmcp::transport::stdio()).await?.waiting().await.
pub async fn serve<S, F>(mode: Mode, factory: F) -> anyhow::Result<()>
where
    S: rmcp::ServerHandler,
    F: Fn() -> S + Send + Sync + Clone + 'static,
{
    match mode {
        Mode::Stdio => {
            let service = factory();
            let running = service
                .serve(rmcp::transport::stdio())
                .await
                .map_err(|e| anyhow::anyhow!("stdio serve: {e:?}"))?;
            let _ = running.waiting().await;
            Ok(())
        }
        Mode::Http => {
            let cfg = KitConfig::from_env()?;
            crate::observe::init(&factory().get_info().server_info.name);
            let ct = tokio_util::sync::CancellationToken::new();
            let on_signal = ct.clone();
            tokio::spawn(async move {
                shutdown_signal().await;
                on_signal.cancel();
            });
            let listener = tokio::net::TcpListener::bind(cfg.bind).await?;
            serve_http(listener, &cfg, factory, ct).await
        }
        Mode::Healthcheck => health::healthcheck(),
    }
}

/// Chờ SIGTERM hoặc ctrl_c. Không đăng ký được tín hiệu nào thì chờ mãi (không tự tắt server).
async fn shutdown_signal() {
    let ctrl_c = async {
        if tokio::signal::ctrl_c().await.is_err() {
            std::future::pending::<()>().await;
        }
    };
    #[cfg(unix)]
    let term = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut s) => {
                s.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => {},
        () = term => {},
    }
}

/// Nội bộ: chạy router trên listener tới khi `ct` bị cancel. `serve` và test dùng chung.
pub(crate) async fn serve_http<S, F>(
    listener: tokio::net::TcpListener,
    cfg: &KitConfig,
    factory: F,
    ct: tokio_util::sync::CancellationToken,
) -> anyhow::Result<()>
where
    S: rmcp::ServerHandler,
    F: Fn() -> S + Send + Sync + Clone + 'static,
{
    let r = router(cfg, factory, &ct);
    axum::serve(listener, r)
        .with_graceful_shutdown(async move { ct.cancelled().await })
        .await?;
    Ok(())
}

/// Diem vao chung cho main cua MOI server. Thu tu:
/// 1. mode_from_args argv -> eprintln, ExitCode::from(2), KHONG goi build;
/// 2. Healthcheck -> health::healthcheck(): Ok -> SUCCESS, Err -> FAILURE; KHONG goi build;
/// 3. telemetry::init(); build() -> Err -> tracing::error!, FAILURE;
/// 4. serve(mode, factory): Ok -> SUCCESS, Err -> tracing::error!, FAILURE.
pub async fn main<S, F, B>(build: B) -> std::process::ExitCode
where
    S: rmcp::ServerHandler,
    F: Fn() -> S + Send + Sync + Clone + 'static,
    B: FnOnce() -> anyhow::Result<F>,
{
    run_main(&std::env::args().collect::<Vec<_>>(), build).await
}

/// pub(crate): diem vao cho test truyen argv gia.
pub(crate) async fn run_main<S, F, B>(args: &[String], build: B) -> std::process::ExitCode
where
    S: rmcp::ServerHandler,
    F: Fn() -> S + Send + Sync + Clone + 'static,
    B: FnOnce() -> anyhow::Result<F>,
{
    let mode = match mode_from_args(args) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("{e:#}");
            return std::process::ExitCode::from(2);
        }
    };

    if matches!(mode, Mode::Healthcheck) {
        return if crate::health::healthcheck().is_ok() {
            std::process::ExitCode::SUCCESS
        } else {
            std::process::ExitCode::FAILURE
        };
    }

    crate::telemetry::init();
    let factory = match build() {
        Ok(f) => f,
        Err(e) => {
            tracing::error!("{e:#}");
            return std::process::ExitCode::FAILURE;
        }
    };

    match serve(mode, factory).await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!("{e:#}");
            std::process::ExitCode::FAILURE
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn mode_from_args_default_http() {
        assert!(matches!(
            mode_from_args(&["bin".into()]).expect("test setup"),
            Mode::Http
        ));
    }

    #[test]
    fn mode_from_args_stdio() {
        assert!(matches!(
            mode_from_args(&["bin".into(), "--stdio".into()]).expect("test setup"),
            Mode::Stdio
        ));
    }

    #[test]
    fn mode_from_args_healthcheck() {
        assert!(matches!(
            mode_from_args(&["bin".into(), "healthcheck".into()]).expect("test setup"),
            Mode::Healthcheck
        ));
    }

    #[test]
    fn mode_from_args_invalid() {
        assert!(mode_from_args(&["bin".into(), "x".into()]).is_err());
    }

    fn test_cfg() -> (KitConfig, tempfile::TempDir) {
        let dir = tempfile::tempdir().expect("test setup");
        let path = dir.path().join("tok");
        std::fs::write(&path, "test-token").expect("test setup");
        let token = crate::secret::Secret::from_file(&path).unwrap_or_else(|e| panic!("{e:?}"));
        let cfg = KitConfig {
            bind: "127.0.0.1:0".parse().unwrap_or_else(|e| panic!("{e:?}")),
            allowed_hosts: vec!["localhost".into()],
            auth: crate::config::Auth::Bearer(Arc::new(token)),
            max_inflight: 16,
        };
        (cfg, dir)
    }

    async fn spawn_server(
        ct: tokio_util::sync::CancellationToken,
    ) -> (
        std::net::SocketAddr,
        tokio::task::JoinHandle<anyhow::Result<()>>,
    ) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .unwrap_or_else(|e| panic!("bind: {e:?}"));
        let addr = listener.local_addr().unwrap_or_else(|e| panic!("{e:?}"));
        let handle = tokio::spawn(async move {
            let (cfg, _dir) = test_cfg();
            serve_http(listener, &cfg, || FakeServer, ct).await
        });
        (addr, handle)
    }

    #[tokio::test]
    async fn serve_cancel_stops_in_time() {
        let ct = tokio_util::sync::CancellationToken::new();
        let (_addr, handle) = spawn_server(ct.clone()).await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        ct.cancel();
        tokio::time::timeout(Duration::from_secs(2), handle)
            .await
            .unwrap_or_else(|e| panic!("serve did not stop in 2s: {e:?}"))
            .unwrap_or_else(|e| panic!("join: {e:?}"))
            .unwrap_or_else(|e| panic!("serve: {e:?}"));
    }

    #[tokio::test]
    async fn healthcheck_against_real_router_ok() {
        let ct = tokio_util::sync::CancellationToken::new();
        let (addr, _handle) = spawn_server(ct.clone()).await;
        let res = tokio::task::spawn_blocking(move || crate::health::healthcheck_at(addr))
            .await
            .unwrap_or_else(|e| panic!("join: {e:?}"));
        ct.cancel();
        assert!(res.is_ok(), "{res:?}");
    }

    #[derive(Clone)]
    struct FakeServer;

    impl rmcp::ServerHandler for FakeServer {
        fn get_info(&self) -> rmcp::model::ServerConfig {
            rmcp::model::ServerConfig::default()
        }
    }
    #[tokio::test]
    async fn run_main_bad_args_exit_2_without_build() {
        let mut built = false;
        let code = run_main(&["bin".to_string(), "x".to_string()], || {
            built = true;
            Ok(|| FakeServer)
        })
        .await;
        assert_eq!(code, std::process::ExitCode::from(2));
        assert!(!built, "build phai khong duoc goi khi argv loi");
    }

    #[tokio::test]
    async fn run_main_healthcheck_never_builds() {
        let mut built = false;
        let _code = run_main(&["bin".to_string(), "healthcheck".to_string()], || {
            built = true;
            Ok(|| FakeServer)
        })
        .await;
        assert!(!built, "build phai khong duoc goi khi healthcheck (F7)");
    }

    #[tokio::test]
    async fn run_main_build_error_exit_1() {
        let code = run_main(&["bin".to_string(), "--stdio".to_string()], || {
            Err::<fn() -> FakeServer, _>(anyhow::anyhow!("x"))
        })
        .await;
        assert_eq!(code, std::process::ExitCode::FAILURE);
    }
}
