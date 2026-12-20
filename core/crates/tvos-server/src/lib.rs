//! `tvos-server` — Axum HTTP/WebSocket `:8080/ws` transport, static Phone Remote serving, and `/cache` endpoint.

pub mod backend;
pub mod http;
pub mod security;
pub mod ws;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::middleware;
use axum::routing::{get, post};
use thiserror::Error;
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tokio::time::MissedTickBehavior;
use tower_http::cors::CorsLayer;
pub use tvos_protocol::{ClientCommand, CoreEvent};

pub use backend::{BoxFuture, CoreBackend, HealthSnapshot};
use http::{CurlImageFetcher, HttpState, attach_http_routes_with_proxy};
pub use security::{
    PinGuard, PinPolicy, SecurityConfig, SecurityError, SessionToken, TlsConfig,
};
use ws::{WsState, ws_handler};

pub const DEFAULT_PLAYBACK_TICK_MS: u64 = 5_000;

#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub bind_addr: SocketAddr,
    pub remote_dist: Option<PathBuf>,
    pub playback_tick_interval: Duration,
    pub mirror_keys_to_ws: bool,
    pub image_proxy_allowlist: Vec<String>,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            bind_addr: SocketAddr::from(([0, 0, 0, 0], 8080)),
            remote_dist: None,
            playback_tick_interval: Duration::from_millis(DEFAULT_PLAYBACK_TICK_MS),
            mirror_keys_to_ws: false,
            image_proxy_allowlist: Vec::new(),
        }
    }
}

#[derive(Debug, Error)]
pub enum ServerError {
    #[error("failed to bind TCP listener on {addr}: {source}")]
    Bind {
        addr: SocketAddr,
        #[source]
        source: std::io::Error,
    },
    #[error("server IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("security configuration error: {0}")]
    Security(#[from] SecurityError),
}

pub struct RunningServer {
    local_addr: SocketAddr,
    shutdown_tx: Option<oneshot::Sender<()>>,
    server_task: JoinHandle<Result<(), std::io::Error>>,
    ticker_task: JoinHandle<()>,
}

impl RunningServer {
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    pub async fn shutdown(mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        self.ticker_task.abort();
        let _ = self.ticker_task.await;
        let _ = self.server_task.await;
    }
}

pub fn build_router(backend: Arc<dyn CoreBackend>, remote_dist: Option<PathBuf>) -> Router {
    build_router_with_options(backend, remote_dist, false)
}

pub fn build_router_with_options(
    backend: Arc<dyn CoreBackend>,
    remote_dist: Option<PathBuf>,
    mirror_keys_to_ws: bool,
) -> Router {
    build_router_from_config(
        backend,
        &ServerConfig {
            remote_dist,
            mirror_keys_to_ws,
            ..Default::default()
        },
    )
}

pub fn build_router_from_config(
    backend: Arc<dyn CoreBackend>,
    config: &ServerConfig,
) -> Router {
    build_router_with_security(backend, config, None)
}

pub fn build_router_with_security(
    backend: Arc<dyn CoreBackend>,
    config: &ServerConfig,
    pin_guard: Option<Arc<PinGuard>>,
) -> Router {
    let ws_router = Router::new()
        .route("/ws", get(ws_handler))
        .with_state(WsState {
            backend: Arc::clone(&backend),
            mirror_keys_to_ws: config.mirror_keys_to_ws,
        });

    let router = attach_http_routes_with_proxy(
        ws_router,
        HttpState {
            backend,
            remote_dist: config.remote_dist.clone(),
        },
        config.image_proxy_allowlist.clone(),
        Arc::new(CurlImageFetcher),
    );

    if let Some(guard) = pin_guard {
        let auth_routes = Router::new()
            .route("/auth/pin", post(security::auth_pin_handler))
            .with_state(Arc::clone(&guard));
        router
            .merge(auth_routes)
            .layer(middleware::from_fn_with_state(
                guard,
                security::pin_auth_middleware,
            ))
            .layer(CorsLayer::permissive())
    } else {
        router
    }
}

pub async fn start_server(
    backend: Arc<dyn CoreBackend>,
    config: ServerConfig,
) -> Result<RunningServer, ServerError> {
    start_server_with_security(backend, config, SecurityConfig::default()).await
}

pub async fn start_server_with_security(
    backend: Arc<dyn CoreBackend>,
    config: ServerConfig,
    security: SecurityConfig,
) -> Result<RunningServer, ServerError> {
    if let Some(ref tls) = security.tls {
        tls.validate()?;
        return Err(ServerError::Io(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "TLS listener is not supported by this server build; refusing plaintext HTTP fallback",
        )));
    }
    let listener = TcpListener::bind(config.bind_addr)
        .await
        .map_err(|source| ServerError::Bind {
            addr: config.bind_addr,
            source,
        })?;
    let local_addr = listener.local_addr()?;
    let router = build_router_with_security(Arc::clone(&backend), &config, security.pin_guard);

    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
    let server_task = tokio::spawn(async move {
        axum::serve(listener, router)
            .with_graceful_shutdown(async move {
                let _ = shutdown_rx.await;
            })
            .await
    });

    let tick_period = config.playback_tick_interval.max(Duration::from_millis(50));
    let ticker_backend = Arc::clone(&backend);
    let ticker_task = tokio::spawn(async move {
        let mut iv = tokio::time::interval(tick_period);
        iv.set_missed_tick_behavior(MissedTickBehavior::Skip);
        // Skip the initial immediate tick at t=0.
        iv.tick().await;
        loop {
            iv.tick().await;
            let _ = ticker_backend.tick_playback().await;
        }
    });

    Ok(RunningServer {
        local_addr,
        shutdown_tx: Some(shutdown_tx),
        server_task,
        ticker_task,
    })
}
