//! Streamable HTTP MCP transport (know-mcp heritage): served by a light
//! bridge process that forwards tool calls to the daemon; the daemon
//! stays the single owner of the PVE client.
//!
//! When `[server].http_token` is configured, a bearer gate runs in front
//! of `/mcp` (chroma foundation-api precedent: `route_layer` on the MCP
//! routes only, so unmatched paths answer 404 without a token round trip).

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use rmcp::transport::streamable_http_server::{
    session::local::LocalSessionManager, StreamableHttpServerConfig, StreamableHttpService,
};

pub async fn serve(
    config_path: Option<std::path::PathBuf>,
    port_file: Option<std::path::PathBuf>,
) -> anyhow::Result<()> {
    crate::observe::init_from_env();
    let config = pve_core::config::Config::load(config_path.as_deref())?;
    let bind = config.server.http_bind.clone();
    let token = config.server.http_token.clone();
    drop(config);

    let config_path = config_path.clone();
    let service = StreamableHttpService::new(
        move || {
            Ok(crate::mcp::PveMcpServer::with_config_path(
                config_path.clone(),
            ))
        },
        LocalSessionManager::default().into(),
        // Remote mode serves container/LAN deployments addressed by bare
        // IPs (http://192.168.x.x:8766/mcp): the SDK's default allowed-host
        // check rejects non-registered hosts ("Forbidden: Host header is
        // not allowed"). DNS-rebinding protection is the bearer gate's
        // job here, not host allowlisting (chroma precedent).
        StreamableHttpServerConfig::default().disable_allowed_hosts(),
    );
    // Liveness probe for container orchestrators (Docker HEALTHCHECK,
    // compose): answers 200 while the HTTP bridge is serving. Stays
    // OUTSIDE the bearer gate — a health probe must not need a token.
    let healthz_router = axum::Router::new()
        .route("/healthz", axum::routing::get(healthz))
        .with_state(());
    let mut mcp_router = axum::Router::new().nest_service("/mcp", service);
    if let Some(token) = token {
        // route_layer on the MCP sub-router ONLY (chroma precedent): a
        // route_layer added after merging would gate /healthz too — the
        // container probe got 401 in the first remote deployment.
        mcp_router = mcp_router.route_layer(middleware::from_fn_with_state(token, bearer_gate));
    }
    let router = healthz_router.merge(mcp_router);
    let listener = tokio::net::TcpListener::bind(&bind).await?;
    let addr = listener.local_addr()?;
    if let Some(port_file) = &port_file {
        // Atomic replace (temp + rename): a reader never sees a partial
        // port, same contract as the daemon's admin.port.
        let tmp = port_file.with_extension("tmp");
        std::fs::write(&tmp, addr.port().to_string())?;
        std::fs::rename(&tmp, port_file)?;
    }
    eprintln!("MCP streamable HTTP listening on http://{addr}/mcp");
    axum::serve(listener, router)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    crate::observe::shutdown();
    Ok(())
}

/// Liveness answer: version + pid, no secrets.
async fn healthz() -> axum::Json<serde_json::Value> {
    axum::Json(serde_json::json!({
        "ok": true,
        "version": env!("CARGO_PKG_VERSION"),
        "pid": std::process::id(),
    }))
}

/// Bearer gate: `Authorization: Bearer <token>` must match exactly. A
/// missing or wrong token answers 401 with a plain bearer challenge —
/// validated here rather than in tool handlers so a refused token is a
/// status, not a 200 JSON-RPC error clients treat as success.
async fn bearer_gate(
    axum::extract::State(expected): axum::extract::State<String>,
    request: Request<Body>,
    next: Next,
) -> Response {
    let given = bearer_token(request.headers());
    if given == Some(expected.as_str()) {
        return next.run(request).await;
    }
    let mut response = StatusCode::UNAUTHORIZED.into_response();
    response.headers_mut().insert(
        header::WWW_AUTHENTICATE,
        axum::http::HeaderValue::from_static("Bearer realm=\"pve-mcp\""),
    );
    response
}

/// The token of an `Authorization: Bearer <token>` header value.
fn bearer_token(headers: &axum::http::HeaderMap) -> Option<&str> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = value.trim().split_once(' ')?;
    let ok = scheme.eq_ignore_ascii_case("bearer") && !token.is_empty();
    ok.then_some(token)
}
