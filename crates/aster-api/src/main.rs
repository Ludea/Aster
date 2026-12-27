use anyhow::Context;
use aster_config::Settings;
use aster_core::ServiceHealth;
use axum::{routing::get, Json, Router};
use std::net::SocketAddr;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let settings = Settings::from_env().context("failed to load Aster configuration")?;

    let filter = EnvFilter::try_new(&settings.log_filter)
        .unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let app = Router::new()
        .route("/health", get(health))
        .route("/api/v1/health", get(health));

    let address: SocketAddr = settings
        .bind_addr
        .parse()
        .with_context(|| format!("invalid bind address: {}", settings.bind_addr))?;
    let listener = tokio::net::TcpListener::bind(address)
        .await
        .with_context(|| format!("could not bind API listener to {address}"))?;

    tracing::info!(%address, "Aster API listening");
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .context("API server failed")?;

    Ok(())
}

async fn health() -> Json<ServiceHealth> {
    Json(ServiceHealth::api())
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
    tracing::info!("shutdown signal received");
}
